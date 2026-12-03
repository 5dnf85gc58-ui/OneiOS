//! The software FairPlayIOKit bridge's selector map, mirrored from
//! `kernel/patches/oneios-hosted/fairplay/OneiOSFairPlay.cpp` (series 0118).
//! The numbers below are OneiOS's own and **provisional**: until the first
//! staged boot maps fairplayd's real selector ABI (from the
//! `oneios-fairplay: selector N from NAME` log lines), the bridge answers this
//! software identity surface under its own numbers (6 device identity, 7
//! keyseed, 8 verify identity, 9 device type, 10 scoped identity sign) and
//! logs every other selector as a refused `0xe00002c7` with the process name.
//! When a boot names a real number, this table and the kernel's are remapped
//! together — `kernel/tests/host.sh` checks the two agree, so a remap of either
//! breaks the other instead of silently drifting.

/// Selectors 0-5 are the open/init handshake (succeed, no outputs), like
/// libaks's: a failure would make the client drop and reopen on every call.
pub const HANDSHAKE_MAX: u32 = 5;

/// Selector 6: the per-device identity blob (a self-signed certificate).
pub const DEVICE_IDENTITY: u32 = 6;
/// Selector 7: a 32-byte key derived from the device root for a caller label.
pub const KEY_SEED: u32 = 7;
/// Selector 8: verify a presented identity blob's self-signature.
pub const VERIFY_IDENTITY: u32 = 8;
/// Selector 9: the OneiOS device-type answer (mirrors `getDeviceType`: a OneiOS
/// constant plus the device model, never an Apple type code).
pub const DEVICE_TYPE: u32 = 9;
/// Selector 10: a bag-scoped identity sign (mirrors Apple Music's
/// `sign(DataBufferView, IBag, BundleInfoWrapper, byte)`: device id self-signed
/// with a scope label, an optional request payload and an explicit mode byte).
pub const SCOPED_SIGN: u32 = 10;

/// The implemented (provisional) selector map, in selector order.
pub const IMPLEMENTED: &[(u32, &str)] = &[
    (DEVICE_IDENTITY, "device identity"),
    (KEY_SEED, "keyseed"),
    (VERIFY_IDENTITY, "verify identity"),
    (DEVICE_TYPE, "device type"),
    (SCOPED_SIGN, "scoped identity sign"),
];

/// The name of a selector this software bridge knows, for annotating a boot log.
/// `None` for a selector it does not implement (it answers `0xe00002c7`).
pub fn name(selector: u32) -> Option<&'static str> {
    if selector <= HANDSHAKE_MAX {
        return Some("open/init handshake");
    }
    IMPLEMENTED.iter().find(|(s, _)| *s == selector).map(|(_, n)| *n)
}