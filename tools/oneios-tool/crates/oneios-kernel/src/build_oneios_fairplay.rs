//! `oneios-tool kernel gen fairplay` (was kernel/patches/oneios-hosted/keystore/build-oneios-keystore.py's shape).
//!
//! The hosted kernel's FairPlayIOKit bridge archive, built between the two kernel passes from the compile records
//! of the first:
//!
//!   build/oneios-fairplay/liboneiosfairplay.a   OneiOSFairPlay.cpp (the patch folder: oneios_fairplay_start, the
//!                                                IOService of class FairPlayIOKit and its user client, the per-
//!                                                selector logging, the class-key-free handshake)
//!
//! Why: the real com.apple.driver.FairPlayIOKit is FORCE_OUT (obfuscated computed tables); without a service,
//! fairplayd's IOKit channel hangs lockdownd and the apps behind it (droidvm's evidence; docs/userland.md 4a).
//! This archive registers the class and answers/logs every IOConnectCallMethod selector: the open/init
//! handshake (0-5), the device-identity provisioning surface (selector 6 device identity, 7 keyseed, 8 verify
//! identity — per-device root from the Data store's identity, HMAC self-signed certificate; 9 device type —
//! the OneiOS device-type answer; 10 scoped identity sign — device id + scope label + request, mirroring the
//! Android client's sign(DataBufferView, IBag, BundleInfoWrapper, byte)), and a logged refusal for everything
//! else. Default off (oneios-fairplay=1; no booted A/B comparison yet): an S24 Ultra default is not flipped.
//! Not a security boundary; no DRM key operations. The selector map is mirrored in
//! tools/oneios-tool/crates/oneios-corefp/src/selectors.rs (kernel/tests/host.sh checks the two agree).
//!
//! The classes subclass IOService and IOUserClient of the kernel itself, so unlike the software AES no binding to
//! the kernel collection is generated. The static initializer (the OSDefineMetaClassAndStructors register the two
//! classes) is taken out of __mod_init_func and called by oneios_fairplay_start inside a module load.
//!
//! Force-loaded by CONFIG_XNU_EXTRA_LD_ARCHIVES (FORCE_LOADED: tools/oneios-tool/crates/oneios-kernel/
//! hosted_device.rs) and started from oneios_board_late_start (0118-fairplayiokit.patch). kernel/build-hosted.sh
//! adds it to the board's archives. Run by UniXNU's driver in the build tree, with UNIXNU_DEVICE = the device
//! repository. No Apple file is read.

use crate::gen::{self, Compile, Ctx};
use anyhow::Result;

// The symbols the archive must define. The two class-meta symbols are mangled C++ (FairPlayIOKit::gMetaClass etc.)
// with Mach-O's added leading underscore — the names `llvm-nm` prints for the archive this generates.
const REQUIRED: [&str; 5] = ["_oneios_fairplay_start", "_native_fairplay_allocate", "__GLOBAL__sub_I_OneiOSFairPlay.cpp",
                             "__ZN13FairPlayIOKit10gMetaClassE", "__ZN23FairPlayIOKitUserClient10gMetaClassE"];

pub fn main() -> Result<()> {
    let ctx = Ctx::new("build-oneios-fairplay", "run through the kernel build")?;
    let here = ctx.repo.join("kernel/patches/oneios-hosted/fairplay");
    let source = here.join("OneiOSFairPlay.cpp");
    gen::need_files(&[ctx.repo.join("drivers/sources.txt"), source.clone(), ctx.records.join("iokit/DEVELOPMENT/IOPlatformExpert.cpo.json")],
                    |path| format!("build-oneios-fairplay: {} missing", path.display()))?;
    let out = ctx.tree.join("build/oneios-fairplay");
    gen::mkdirs(&out)?;
    let record = ctx.record("iokit")?;
    let compile = Compile { ctx: &ctx, shown: 6000 };
    let object = compile.object(&record, &source, &out.join("OneiOSFairPlay.o"), &[])?;
    // The classes' static initializer registers them: it must run inside the board's module load, not with the
    // kernel's own initializers. Out of __mod_init_func, and global so oneios_fairplay_start can call it.
    let late = out.join("OneiOSFairPlay.late.o");
    gen::late_object(&gen::which("llvm-objcopy", "objcopy"), &object, &late,
                     &["__DATA,__mod_init_func"], "__GLOBAL__sub_I_OneiOSFairPlay.cpp")?;
    let archive = out.join("liboneiosfairplay.a");
    gen::archive(&archive, &[late])?;
    gen::require_definitions(&ctx, &archive, &REQUIRED)?;
    gen::write_objects(&ctx, &out, Some("iokit"), &[source])?;
    println!("build-oneios-fairplay: {} (1 object)", archive.display());
    Ok(())
}

/// The late object's initializer symbol, for the patch's call.
pub fn late_init_symbol() -> &'static str { "__GLOBAL__sub_I_OneiOSFairPlay.cpp" }