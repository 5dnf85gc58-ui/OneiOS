// SPDX-License-Identifier: MIT
//! The Android decoder backend (2026-11-24; README.md "The decoder"): the NDK's AMediaCodec in asynchronous mode, in the
//! oneios-encoder helper process. "video/avc", "video/hevc", "video/x-vnd.on2.vp9" and "video/av01" reach the phone's
//! own decoders (c2.qti.* on the S24 Ultra: `createDecoderByType`; the open's line names it). ByteBuffer output asked
//! as NV12 (COLOR_FormatYUV420SemiPlanar), with no surface: each picture is copied from MediaCodec's output buffer
//! straight into a CAPTURE buffer of the guest's, in the media pool the helper maps ([`crate::decoder::Core`] does the
//! copy, the format's stride, slice height and crop as MediaCodec says them; a P010 picture of a 10-bit stream comes
//! out 8-bit, its high bytes).
//!
//! **CRITICAL (`ALooper` re-entrancy rule, fixed 2026-12-03):** `libmediandk.so` dispatches `AMediaCodec`'s async
//! callbacks (`onAsyncInputAvailable`, `onAsyncOutputAvailable`, `onAsyncFormatChanged`, `onAsyncError`) on the SAME
//! `"NDK MediaCodec_"` `ALooper` thread that services `MediaCodec::queueInputBuffer`, `releaseOutputBuffer`,
//! `getOutputFormat`, `flush`, and `stop` via `AMessage::postAndAwaitResponse`. Calling ANY `AMediaCodec_*` method
//! from inside an async callback self-deadlocks `"NDK MediaCodec_"` permanently (and then blocks `AMediaCodec_stop` on
//! session close in `futex_wait_queue`). Therefore the NDK callbacks ONLY push lightweight events into an
//! [`AsyncInbox`] and return in <1 µs (reading `on_format`'s keys directly from its `AMediaFormat*` argument, never
//! calling `AMediaCodec_getOutputFormat`), while a dedicated per-session `dec-worker` thread sleeps on its `Condvar`
//! (zero polling) and executes all `AMediaCodec_*` calls off the looper thread.

#[cfg(any(target_os = "android", test))]
mod async_driver {
    use super::DecodeLog;
    use crate::decoder::{Core, DecCodec, Decoder, OutInfo, OutLayout};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::thread::JoinHandle;

    /// Lifecycle methods of an asynchronous codec executed exclusively on the per-session `dec-worker` thread (never on
    /// the NDK `"NDK MediaCodec_"` callback looper thread).
    pub(crate) trait AsyncCodec: DecCodec + Send + 'static {
        /// Flushes the codec after a drain (`AMediaCodec_flush`).
        fn flush(&mut self) -> Result<(), i32>;
        /// Restarts the codec after a flush (`AMediaCodec_start`).
        fn start(&mut self) -> Result<(), i32>;
        /// Stops and deletes the codec on close (`AMediaCodec_stop` + `AMediaCodec_delete`).
        fn stop_and_delete(&mut self);
    }

    pub(crate) enum AsyncEvent {
        Input(u64, usize),
        Output(u64, usize, OutInfo),
        Format(Option<OutLayout>, String),
        Error(i32, i32, String),
        Feed(Vec<u8>, i64),
        Capture(u32, u64, u64),
        ResetCapture,
        Drain,
        Restart,
        Close,
    }

    /// Lock-free-callback-friendly FIFO mailbox between NDK async callbacks / helper main thread and `dec-worker`.
    pub(crate) struct AsyncInbox {
        pub(crate) flushing: AtomicBool,
        pub(crate) generation: AtomicU64,
        queue: Mutex<VecDeque<AsyncEvent>>,
        cond: Condvar,
    }

    impl AsyncInbox {
        pub(crate) fn new() -> Arc<AsyncInbox> {
            Arc::new(AsyncInbox {
                flushing: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                queue: Mutex::new(VecDeque::new()),
                cond: Condvar::new(),
            })
        }

        pub(crate) fn push(&self, ev: AsyncEvent) {
            self.queue.lock().unwrap_or_else(PoisonError::into_inner).push_back(ev);
            self.cond.notify_one();
        }

        pub(crate) fn set_flushing(&self, flushing: bool) {
            self.flushing.store(flushing, Ordering::Release);
        }

        pub(crate) fn push_input(&self, index: usize) {
            if self.flushing.load(Ordering::Acquire) {
                return;
            }
            let gen = self.generation.load(Ordering::Acquire);
            self.push(AsyncEvent::Input(gen, index));
        }

        pub(crate) fn push_output(&self, index: usize, info: OutInfo) {
            if self.flushing.load(Ordering::Acquire) {
                return;
            }
            let gen = self.generation.load(Ordering::Acquire);
            self.push(AsyncEvent::Output(gen, index, info));
        }

        pub(crate) fn push_format(&self, layout: Option<OutLayout>, said: String) {
            if self.flushing.load(Ordering::Acquire) {
                return;
            }
            self.push(AsyncEvent::Format(layout, said));
        }

        pub(crate) fn push_error(&self, error: i32, action: i32, detail: String) {
            self.push(AsyncEvent::Error(error, action, detail));
        }

        fn pop(&self) -> AsyncEvent {
            let mut q = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(ev) = q.pop_front() {
                    return ev;
                }
                q = self.cond.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// Runs all `Core` and `AsyncCodec` operations off the NDK callback looper thread.
    pub(crate) struct AsyncDecoder {
        inbox: Arc<AsyncInbox>,
        worker: Option<JoinHandle<()>>,
        /// Extra strong ref held on behalf of C callback userdata until `worker` finishes `stop_and_delete()`.
        callback_ref: Option<*const AsyncInbox>,
    }

    // SAFETY: `callback_ref` is an `Arc::into_raw` pointer reclaimed only after `worker` joins and deletes the codec.
    unsafe impl Send for AsyncDecoder {}

    impl AsyncDecoder {
        pub(crate) fn spawn<C: AsyncCodec>(
            inbox: Arc<AsyncInbox>,
            callback_ref: Option<*const AsyncInbox>,
            mut codec: C,
            mut core: Core,
            log: DecodeLog,
            what: String,
        ) -> Result<AsyncDecoder, String> {
            let worker_inbox = Arc::clone(&inbox);
            let worker = std::thread::Builder::new()
                .name("dec-worker".into())
                .spawn(move || {
                    let mut cur_gen = worker_inbox.generation.load(Ordering::Acquire);
                    let mut errors = 0u32;
                    loop {
                        match worker_inbox.pop() {
                            AsyncEvent::Input(gen, index) => {
                                if gen == cur_gen {
                                    core.input_available(&mut codec, index);
                                }
                            }
                            AsyncEvent::Output(gen, index, info) => {
                                if gen == cur_gen {
                                    core.output_available(&mut codec, index, info);
                                }
                            }
                            AsyncEvent::Format(layout, said) => {
                                (log)(layout.is_none(), &format!("decoder: {what}: {said}"));
                                core.format_changed(layout);
                            }
                            AsyncEvent::Error(error, action, detail) => {
                                errors += 1;
                                if errors <= 3 {
                                    (log)(
                                        true,
                                        &format!(
                                            "decoder: {what}: MediaCodec error {error} (action {action}) {detail}"
                                        ),
                                    );
                                }
                            }
                            AsyncEvent::Feed(data, pts) => core.feed(&mut codec, &data, pts),
                            AsyncEvent::Capture(index, offset, size) => core.capture(&mut codec, index, offset, size),
                            AsyncEvent::ResetCapture => core.reset_capture(),
                            AsyncEvent::Drain => core.drain(&mut codec),
                            AsyncEvent::Restart => {
                                worker_inbox.flushing.store(true, Ordering::Release);
                                cur_gen = worker_inbox.generation.fetch_add(1, Ordering::AcqRel) + 1;
                                let flushed = codec.flush();
                                core.flushed();
                                worker_inbox.flushing.store(false, Ordering::Release);
                                let started = codec.start();
                                if flushed.is_err() || started.is_err() {
                                    (log)(
                                        true,
                                        &format!(
                                            "decoder: {what}: the start after a drain failed (flush {}, start {})",
                                            flushed.err().unwrap_or(0),
                                            started.err().unwrap_or(0),
                                        ),
                                    );
                                }
                            }
                            AsyncEvent::Close => {
                                worker_inbox.flushing.store(true, Ordering::Release);
                                break;
                            }
                        }
                    }
                    codec.stop_and_delete();
                })
                .map_err(|e| format!("spawn dec-worker: {e}"))?;
            Ok(AsyncDecoder { inbox, worker: Some(worker), callback_ref })
        }
    }

    impl Decoder for AsyncDecoder {
        fn feed(&mut self, data: &[u8], pts: i64) -> Result<(), i32> {
            self.inbox.push(AsyncEvent::Feed(data.to_vec(), pts));
            Ok(())
        }

        fn capture(&mut self, index: u32, offset: u64, size: u64) {
            self.inbox.push(AsyncEvent::Capture(index, offset, size));
        }

        fn reset_capture(&mut self) {
            self.inbox.push(AsyncEvent::ResetCapture);
        }

        fn drain(&mut self) -> Result<(), i32> {
            self.inbox.push(AsyncEvent::Drain);
            Ok(())
        }

        fn restart(&mut self) -> Result<(), i32> {
            self.inbox.push(AsyncEvent::Restart);
            Ok(())
        }
    }

    impl Drop for AsyncDecoder {
        fn drop(&mut self) {
            self.inbox.set_flushing(true);
            self.inbox.push(AsyncEvent::Close);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
            if let Some(raw) = self.callback_ref.take() {
                // SAFETY: `worker` has finished `stop_and_delete()` (`AMediaCodec_delete`), so no callback can run again.
                unsafe { drop(Arc::from_raw(raw)) };
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use ffi::NdkDecodeBackend;

/// The log line a decoder writes (an error when the first is true): the helper's link.
pub type DecodeLog = std::sync::Arc<dyn Fn(bool, &str) + Send + Sync>;

#[cfg(target_os = "android")]
mod ffi {
    use super::async_driver::{AsyncCodec, AsyncDecoder, AsyncInbox};
    use super::DecodeLog;
    use crate::backend_ndk::{set_open_step, BufferInfo, COLOR_FORMAT_NV12};
    use crate::decoder::{Core, DecCodec, DecodeBackend, DecodeSink, Decoder, OutInfo, OutLayout, PoolMem};
    use crate::proto::*;
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::Arc;
    use std::time::Instant;

    #[repr(C)]
    struct AMediaCodec {
        _p: [u8; 0],
    }
    #[repr(C)]
    struct AMediaFormat {
        _p: [u8; 0],
    }
    const AMEDIA_OK: i32 = 0;

    /// AMediaCodecOnAsyncNotifyCallback (API 28), passed by value.
    #[repr(C)]
    struct Callbacks {
        input: unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32),
        output: unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32, *mut BufferInfo),
        format: unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, *mut AMediaFormat),
        error: unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32, i32, *const c_char),
    }

    extern "C" {
        static AMEDIAFORMAT_KEY_MIME: *const c_char;
        static AMEDIAFORMAT_KEY_WIDTH: *const c_char;
        static AMEDIAFORMAT_KEY_HEIGHT: *const c_char;
        static AMEDIAFORMAT_KEY_COLOR_FORMAT: *const c_char;
        static AMEDIAFORMAT_KEY_MAX_INPUT_SIZE: *const c_char;
        fn AMediaCodec_createDecoderByType(mime: *const c_char) -> *mut AMediaCodec;
        fn AMediaCodec_setAsyncNotifyCallback(c: *mut AMediaCodec, cb: Callbacks, user: *mut c_void) -> i32;
        fn AMediaCodec_configure(
            c: *mut AMediaCodec,
            f: *const AMediaFormat,
            surface: *mut c_void,
            crypto: *mut c_void,
            flags: u32,
        ) -> i32;
        fn AMediaCodec_start(c: *mut AMediaCodec) -> i32;
        fn AMediaCodec_stop(c: *mut AMediaCodec) -> i32;
        fn AMediaCodec_flush(c: *mut AMediaCodec) -> i32;
        fn AMediaCodec_delete(c: *mut AMediaCodec) -> i32;
        fn AMediaCodec_getName(c: *mut AMediaCodec, name: *mut *mut c_char) -> i32;
        fn AMediaCodec_releaseName(c: *mut AMediaCodec, name: *mut c_char);
        fn AMediaCodec_getInputBuffer(c: *mut AMediaCodec, idx: usize, size: *mut usize) -> *mut u8;
        fn AMediaCodec_queueInputBuffer(
            c: *mut AMediaCodec,
            idx: usize,
            offset: libc::off_t,
            size: usize,
            time: u64,
            flags: u32,
        ) -> i32;
        fn AMediaCodec_getOutputBuffer(c: *mut AMediaCodec, idx: usize, size: *mut usize) -> *mut u8;
        fn AMediaCodec_releaseOutputBuffer(c: *mut AMediaCodec, idx: usize, render: bool) -> i32;
        fn AMediaFormat_new() -> *mut AMediaFormat;
        fn AMediaFormat_delete(f: *mut AMediaFormat) -> i32;
        fn AMediaFormat_setString(f: *mut AMediaFormat, name: *const c_char, value: *const c_char);
        fn AMediaFormat_setInt32(f: *mut AMediaFormat, name: *const c_char, value: i32);
        fn AMediaFormat_getInt32(f: *mut AMediaFormat, name: *const c_char, out: *mut i32) -> bool;
        fn AMediaFormat_getRect(
            f: *mut AMediaFormat,
            name: *const c_char,
            left: *mut i32,
            top: *mut i32,
            right: *mut i32,
            bottom: *mut i32,
        ) -> bool;
    }

    fn mime(codec: u32) -> &'static CStr {
        match codec {
            MEDIA_PIXFMT_HEVC => c"video/hevc",
            MEDIA_PIXFMT_VP9 => c"video/x-vnd.on2.vp9",
            MEDIA_PIXFMT_AV1 => c"video/av01",
            _ => c"video/avc",
        }
    }

    /// MediaCodec handle owned exclusively by `dec-worker` (never touched from NDK async callbacks).
    struct NdkCodec {
        codec: *mut AMediaCodec,
    }

    // SAFETY: `NdkCodec` is moved to `dec-worker` once and used only by that thread until `stop_and_delete`.
    unsafe impl Send for NdkCodec {}

    impl DecCodec for NdkCodec {
        fn input_buffer(&mut self, index: usize) -> Option<&mut [u8]> {
            let mut cap = 0;
            // SAFETY: an input buffer MediaCodec gave us (onAsyncInputAvailable): ours until it is queued.
            unsafe {
                let p = AMediaCodec_getInputBuffer(self.codec, index, &mut cap);
                (!p.is_null()).then(|| std::slice::from_raw_parts_mut(p, cap))
            }
        }

        fn queue_input(&mut self, index: usize, size: usize, pts: i64, flags: u32) -> bool {
            // SAFETY: an input buffer of ours, called off the NDK callback looper thread.
            unsafe { AMediaCodec_queueInputBuffer(self.codec, index, 0, size, pts as u64, flags) == AMEDIA_OK }
        }

        fn output_buffer(&mut self, index: usize) -> Option<&[u8]> {
            let mut cap = 0;
            // SAFETY: an output buffer MediaCodec gave us (onAsyncOutputAvailable): readable until released.
            unsafe {
                let p = AMediaCodec_getOutputBuffer(self.codec, index, &mut cap);
                (!p.is_null()).then(|| std::slice::from_raw_parts(p, cap))
            }
        }

        fn release_output(&mut self, index: usize) {
            // SAFETY: an output buffer of ours, called off the NDK callback looper thread.
            unsafe { AMediaCodec_releaseOutputBuffer(self.codec, index, false) };
        }
    }

    impl AsyncCodec for NdkCodec {
        fn flush(&mut self) -> Result<(), i32> {
            // SAFETY: our started codec, called off the NDK callback looper thread.
            let rc = unsafe { AMediaCodec_flush(self.codec) };
            if rc == AMEDIA_OK {
                Ok(())
            } else {
                Err(rc)
            }
        }

        fn start(&mut self) -> Result<(), i32> {
            // SAFETY: our flushed codec, called off the NDK callback looper thread.
            let rc = unsafe { AMediaCodec_start(self.codec) };
            if rc == AMEDIA_OK {
                Ok(())
            } else {
                Err(rc)
            }
        }

        fn stop_and_delete(&mut self) {
            if !self.codec.is_null() {
                // SAFETY: stopped and deleted once; callbacks are ignored via `flushing` and do not call MediaCodec.
                unsafe {
                    AMediaCodec_stop(self.codec);
                    AMediaCodec_delete(self.codec);
                }
                self.codec = std::ptr::null_mut();
            }
        }
    }

    /// Callback userdata: `Arc::into_raw` of the session's `AsyncInbox` plus a tiny description string.
    /// Actually `AsyncInbox` itself is `callback_ref`; we format `what` in `on_format` without needing extra state by
    /// letting `on_format` return the description and `dec-worker` prepend `decoder: {what}: ` — or keep `what` right
    /// on the worker!
    ///
    /// # Safety
    /// `user` is the `Arc::into_raw` pointer of this session's `AsyncInbox`, alive until after `AMediaCodec_delete`.
    unsafe fn inbox<'a>(user: *mut c_void) -> &'a AsyncInbox {
        // SAFETY: the caller's promise.
        unsafe { &*(user as *const AsyncInbox) }
    }

    unsafe extern "C" fn on_input(_codec: *mut AMediaCodec, user: *mut c_void, index: i32) {
        if index < 0 {
            return;
        }
        // SAFETY: the session's userdata (set_async's); never calls AMediaCodec_* on this looper thread.
        unsafe { inbox(user) }.push_input(index as usize);
    }

    unsafe extern "C" fn on_output(_codec: *mut AMediaCodec, user: *mut c_void, index: i32, info: *mut BufferInfo) {
        if index < 0 || info.is_null() {
            return;
        }
        // SAFETY: the session's userdata and MediaCodec's BufferInfo, valid during the callback.
        let (ib, info) = unsafe { (inbox(user), *info) };
        let info = OutInfo {
            offset: usize::try_from(info.offset).unwrap_or(0),
            size: usize::try_from(info.size).unwrap_or(0),
            pts: info.presentation_time_us,
            flags: info.flags,
        };
        ib.push_output(index as usize, info);
    }

    /// Reads the output format directly from the `AMediaFormat*` argument (pure in-memory `AMessage` read; NEVER calls
    /// `AMediaCodec_getOutputFormat`, which would self-deadlock `"NDK MediaCodec_"` looper, and NEVER deletes `format`,
    /// which `libmediandk` owns).
    unsafe extern "C" fn on_format(_codec: *mut AMediaCodec, user: *mut c_void, format: *mut AMediaFormat) {
        if format.is_null() {
            return;
        }
        // SAFETY: `user` is our `AsyncInbox`; `format` is valid for the duration of this callback.
        let (ib, layout, said) = unsafe {
            let ib = inbox(user);
            let int = |key: &CStr| {
                let mut v = 0;
                AMediaFormat_getInt32(format, key.as_ptr(), &mut v).then_some(v)
            };
            let (w, h) = (int(c"width").unwrap_or(0), int(c"height").unwrap_or(0));
            let (stride, slice, color) = (int(c"stride"), int(c"slice-height"), int(c"color-format"));
            let (mut l, mut t, mut r, mut b) = (0, 0, 0, 0);
            let crop = if AMediaFormat_getRect(format, c"crop".as_ptr(), &mut l, &mut t, &mut r, &mut b) {
                Some((l, t, r, b))
            } else {
                match (int(c"crop-left"), int(c"crop-top"), int(c"crop-right"), int(c"crop-bottom")) {
                    (Some(l), Some(t), Some(r), Some(b)) => Some((l, t, r, b)),
                    _ => None,
                }
            };
            let layout = OutLayout::from_format(w, h, stride, slice, color, crop);
            let said = format!(
                "output {w}x{h}, stride {}, slice height {}, color format {:#x}, crop {:?}: {}",
                stride.unwrap_or(-1),
                slice.unwrap_or(-1),
                color.unwrap_or(-1),
                crop,
                if layout.is_some() { "taken" } else { "NOT TAKEN (no picture comes out)" }
            );
            (ib, layout, said)
        };
        ib.push_format(layout, said);
    }

    unsafe extern "C" fn on_error(
        _codec: *mut AMediaCodec,
        user: *mut c_void,
        error: i32,
        action: i32,
        detail: *const c_char,
    ) {
        // SAFETY: the session's userdata; MediaCodec's C string, valid during the callback.
        let (ib, detail) = unsafe {
            let detail = if detail.is_null() { "".into() } else { CStr::from_ptr(detail).to_string_lossy() };
            (inbox(user), detail.into_owned())
        };
        ib.push_error(error, action, detail);
    }

    /// The backend ("mediacodec").
    pub struct NdkDecodeBackend {
        pool: PoolMem,
        log: DecodeLog,
    }

    impl NdkDecodeBackend {
        pub fn new(pool: PoolMem, log: DecodeLog) -> NdkDecodeBackend {
            NdkDecodeBackend { pool, log }
        }
    }

    impl DecodeBackend for NdkDecodeBackend {
        fn name(&self) -> &'static str {
            "mediacodec"
        }

        fn open_decoder(&self, codec: u32, width: u32, height: u32, sink: DecodeSink) -> Option<Box<dyn Decoder>> {
            decoder_index(codec)?;
            let start = Instant::now();
            let what = format!("{} {width}x{height}", codec_name(codec));
            // SAFETY: NDK calls with valid C strings; every object made here is deleted here or by `dec-worker`.
            unsafe {
                set_open_step(2);
                let c = AMediaCodec_createDecoderByType(mime(codec).as_ptr());
                if c.is_null() {
                    set_open_step(0);
                    (self.log)(true, &format!("decoder: no MediaCodec decoder for {what}"));
                    return None;
                }
                let inbox = AsyncInbox::new();
                let callback_ref = Arc::into_raw(Arc::clone(&inbox));
                let fail = |step: &str, rc: i32| {
                    inbox.set_flushing(true);
                    AMediaCodec_delete(c);
                    drop(Arc::from_raw(callback_ref));
                    set_open_step(0);
                    (self.log)(true, &format!("decoder: {what}: {step} failed ({rc})"));
                    None
                };
                let callbacks = Callbacks { input: on_input, output: on_output, format: on_format, error: on_error };
                let rc = AMediaCodec_setAsyncNotifyCallback(c, callbacks, callback_ref as *mut c_void);
                if rc != AMEDIA_OK {
                    return fail("AMediaCodec_setAsyncNotifyCallback", rc);
                }
                let f = AMediaFormat_new();
                AMediaFormat_setString(f, AMEDIAFORMAT_KEY_MIME, mime(codec).as_ptr());
                AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_WIDTH, width as i32);
                AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_HEIGHT, height as i32);
                AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_COLOR_FORMAT, COLOR_FORMAT_NV12);
                // Let Iris 3.3 DCVS scale video/DDR/LLCC clocks down to playback FPS (priority=1 non-realtime) and
                // output linear 8-bit NV12 directly without extra UBWC detiling in Codec2 (ignored on non-QTI HALs).
                AMediaFormat_setInt32(f, c"priority".as_ptr(), 1);
                AMediaFormat_setInt32(f, c"vendor.qti-ext-dec-linear-color-format.value".as_ptr(), 1);
                // the guest's OUTPUT buffers hold up to 4 MiB (media_device DEC_OUTPUT_MAX)
                let input = if u64::from(width) * u64::from(height) > 1920 * 1088 { 4 << 20 } else { 2 << 20 };
                AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_MAX_INPUT_SIZE, input);
                set_open_step(3);
                let rc = AMediaCodec_configure(c, f, std::ptr::null_mut(), std::ptr::null_mut(), 0);
                AMediaFormat_delete(f);
                if rc != AMEDIA_OK {
                    return fail("AMediaCodec_configure", rc);
                }
                set_open_step(4);
                let rc = AMediaCodec_start(c);
                if rc != AMEDIA_OK {
                    return fail("AMediaCodec_start", rc);
                }
                set_open_step(0);
                let mut name: *mut c_char = std::ptr::null_mut();
                let named = if AMediaCodec_getName(c, &mut name) == AMEDIA_OK && !name.is_null() {
                    let n = CStr::from_ptr(name).to_string_lossy().into_owned();
                    AMediaCodec_releaseName(c, name);
                    n
                } else {
                    "?".into()
                };
                let core = Core::new(codec, self.pool, sink);
                let dec = match AsyncDecoder::spawn(
                    inbox,
                    Some(callback_ref),
                    NdkCodec { codec: c },
                    core,
                    self.log.clone(),
                    what.clone(),
                ) {
                    Ok(dec) => dec,
                    Err(why) => {
                        // `inbox` and `callback_ref` were moved into `spawn`; stop & delete `c` manually on failure.
                        AMediaCodec_stop(c);
                        AMediaCodec_delete(c);
                        drop(Arc::from_raw(callback_ref));
                        (self.log)(true, &format!("decoder: {what}: {why}"));
                        return None;
                    }
                };
                (self.log)(false, &format!("decoder: {what}: {named}, opened in {} ms", start.elapsed().as_millis()));
                Some(Box::new(dec))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::async_driver::{AsyncCodec, AsyncDecoder, AsyncEvent, AsyncInbox};
    use super::DecodeLog;
    use crate::decoder::{CapLayout, Core, DecCodec, DecEvent, Decoder, OutInfo, PoolMem, StubCodec, DEC_FLAG_END_OF_STREAM};
    use crate::proto::MEDIA_PIXFMT_H264;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    struct FakeAsyncCodec {
        inner: StubCodec,
        inbox: Arc<AsyncInbox>,
        looper_tid: Arc<Mutex<Option<ThreadId>>>,
        flushes: Arc<AtomicUsize>,
        starts: Arc<AtomicUsize>,
        stopped: Arc<AtomicBool>,
        called_on_looper: Arc<AtomicBool>,
    }

    impl FakeAsyncCodec {
        fn check_off_looper(&self) {
            if let Some(tid) = *self.looper_tid.lock().unwrap() {
                if std::thread::current().id() == tid {
                    self.called_on_looper.store(true, Ordering::SeqCst);
                }
            }
        }

        fn drive_callbacks(&mut self) {
            let freed = self.inner.run();
            let outs: Vec<(usize, OutInfo)> = self.inner.out.drain(..).collect();
            let inbox = Arc::clone(&self.inbox);
            let looper_tid = Arc::clone(&self.looper_tid);
            // Deliver callbacks on a separate thread simulating Android's `"NDK MediaCodec_"` ALooper.
            let _ = std::thread::spawn(move || {
                *looper_tid.lock().unwrap() = Some(std::thread::current().id());
                for (index, info) in outs {
                    if index == usize::MAX {
                        inbox.push_output(0, OutInfo { flags: DEC_FLAG_END_OF_STREAM, ..OutInfo::default() });
                    } else {
                        inbox.push_output(index, info);
                    }
                }
                for i in freed {
                    inbox.push_input(i);
                }
            })
            .join();
        }
    }

    impl DecCodec for FakeAsyncCodec {
        fn input_buffer(&mut self, index: usize) -> Option<&mut [u8]> {
            self.check_off_looper();
            self.inner.input_buffer(index)
        }

        fn queue_input(&mut self, index: usize, size: usize, pts: i64, flags: u32) -> bool {
            self.check_off_looper();
            let ok = self.inner.queue_input(index, size, pts, flags);
            self.drive_callbacks();
            ok
        }

        fn output_buffer(&mut self, index: usize) -> Option<&[u8]> {
            self.check_off_looper();
            self.inner.output_buffer(index)
        }

        fn release_output(&mut self, index: usize) {
            self.check_off_looper();
            self.inner.release_output(index);
            self.drive_callbacks();
        }
    }

    impl AsyncCodec for FakeAsyncCodec {
        fn flush(&mut self) -> Result<(), i32> {
            self.check_off_looper();
            self.flushes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn start(&mut self) -> Result<(), i32> {
            self.check_off_looper();
            self.starts.fetch_add(1, Ordering::SeqCst);
            let inbox = Arc::clone(&self.inbox);
            for i in self.inner.first_inputs() {
                inbox.push_input(i);
            }
            Ok(())
        }

        fn stop_and_delete(&mut self) {
            self.check_off_looper();
            self.stopped.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn async_decoder_runs_all_codec_calls_off_callback_looper_and_discards_stale_post_flush_events() {
        let mut mem = vec![0u8; 1 << 20];
        // SAFETY: `mem` lives until after `dec` is dropped and its worker joined.
        let pool = unsafe { PoolMem::new(mem.as_mut_ptr(), mem.len() as u64) }.unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let evs = Arc::clone(&events);
        let sink = Arc::new(move |e: DecEvent| evs.lock().unwrap().push(e));
        let logs = Arc::new(Mutex::new(Vec::new()));
        let lg = Arc::clone(&logs);
        let log: DecodeLog = Arc::new(move |err, line| lg.lock().unwrap().push((err, line.to_owned())));

        let inbox = AsyncInbox::new();
        let stub = StubCodec::new(64, 32);
        let layout = stub.layout();
        let first_inputs = stub.first_inputs();
        let looper_tid = Arc::new(Mutex::new(None));
        let flushes = Arc::new(AtomicUsize::new(0));
        let starts = Arc::new(AtomicUsize::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let called_on_looper = Arc::new(AtomicBool::new(false));

        let fake = FakeAsyncCodec {
            inner: stub,
            inbox: Arc::clone(&inbox),
            looper_tid: Arc::clone(&looper_tid),
            flushes: Arc::clone(&flushes),
            starts: Arc::clone(&starts),
            stopped: Arc::clone(&stopped),
            called_on_looper: Arc::clone(&called_on_looper),
        };
        let core = Core::new(MEDIA_PIXFMT_H264, pool, sink);
        let mut dec = AsyncDecoder::spawn(Arc::clone(&inbox), None, fake, core, log, "H.264 64x32".into()).unwrap();

        // Simulate MediaCodec's initial input callbacks + format callback arriving from the looper thread.
        for i in first_inputs {
            inbox.push_input(i);
        }
        inbox.push_format(Some(layout), "decoder: output 64x32".into());

        let cap = CapLayout { width: 64, height: 32, stride: 64 };
        dec.capture(0, 0, cap.bytes());
        dec.capture(1, 65536, cap.bytes());
        dec.feed(&[0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3], 10).unwrap();
        dec.feed(&[0, 0, 0, 1, 0x41, 4], 11).unwrap();
        dec.drain().unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if events.lock().unwrap().iter().any(|e| matches!(e, DecEvent::Eos)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        {
            let got = events.lock().unwrap();
            assert_eq!(got.len(), 4, "expected Format + 2 Frames + Eos, got {got:?}");
            assert_eq!(got[0], DecEvent::Format(cap));
            assert!(matches!(got[1], DecEvent::Frame { pts: 10, error: false, .. }));
            assert!(matches!(got[2], DecEvent::Frame { pts: 11, error: false, .. }));
            assert_eq!(got[3], DecEvent::Eos);
        }

        // Restart flushes + restarts off-looper and bumps generation so any stale pre-flush callback is ignored.
        let stale_gen = inbox.generation.load(Ordering::Acquire);
        dec.restart().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && starts.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(flushes.load(Ordering::SeqCst), 1);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert!(inbox.generation.load(Ordering::Acquire) > stale_gen);

        // Stale output callback with old generation must NOT trigger a spurious DecEvent::Eos.
        inbox.push(AsyncEvent::Output(stale_gen, 0, OutInfo { flags: DEC_FLAG_END_OF_STREAM, ..OutInfo::default() }));
        inbox.push_error(-10000, 1, "synthetic".into());

        drop(dec);
        assert!(stopped.load(Ordering::SeqCst), "Drop must wait for dec-worker to run stop_and_delete()");
        assert!(!called_on_looper.load(Ordering::SeqCst), "codec methods must never run on the callback looper thread");
        assert_eq!(events.lock().unwrap().len(), 4, "stale pre-flush output callback must be discarded");
        assert!(logs.lock().unwrap().iter().any(|(err, s)| *err && s.contains("synthetic")));
    }
}
