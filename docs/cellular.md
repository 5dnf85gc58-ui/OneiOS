# Cellular: mobile data, SIM, SMS, calls and eSIM for iOS (feasibility and plan, 2026-12-05)

The owner, 2026-12: "see if we can enable SIM control and eSIMs and SIM data and whatnot". This file holds what the
phone and iOS 27 have, what of it is feasible on the hosted design, in what order, and what was built. Marks: **[F]**
read on the phone or in a file with the command given; **[I]** inference; **[U]** unknown until a phone session;
**[E]** an effort estimate (a guess, in working days of one agent with phone access).

**Status.** iOS has no cellular anything today: no baseband node in the device tree, CommCenter runs as
`CommCenter-noncellular` ([userland.md](userland.md) section 4). The one route for iOS's data over the phone's mobile
data is `wifi=cell` (`runtime/bridges/wifi/cell.rs` + `net/oneios-net.sh`): built and host-tested, **never run on the
phone**. New with this file: `runtime/bridges/cell/` (`onecell`), a parser of the phone's telephony state and the
`wifi=cell` verdict, host-tested on the owner's phone's own text (section 9). Nothing here was booted.

## 1. The phone's telephony (SM-S928B, S928BXXS6EZJ1, Android 17 / SDK 37, vendor SDK 34) [F, 2026-12-05]

Read with adb beside One UI, nothing changed (`adb -s <serial> shell ...`; `su -c` where marked):

| Fact | Value | Command |
|---|---|---|
| SIMs | both slots `ABSENT`; radio on (`mRadioPowerState=1`), both slots out of service; mobile data off | `getprop gsm.sim.state`, `dumpsys telephony.registry`, `settings get global mobile_data` (0) |
| Multi-SIM | `dsds` (dual SIM, dual standby: one data SIM at a time; `mMaxActiveDataSubscriptions=2`) | `getprop persist.radio.multisim.config` |
| eSIM | an eUICC (`Euicc enabled=true`); 16 stored subscriptions of which 6 are eSIM profiles, **none active**; LPA `com.samsung.euicc.service.EuiccServiceImpl` (Samsung's), Google's `com.google.android.euicc` also runs; `persist.radio.esim.slotswitch=tsds2` | `dumpsys isub` (counts only: it prints ICCIDs and numbers), `dumpsys econtroller`, `ps -A` |
| Baseband | `S928BXXS6EZJ1`, `gsm.version.ril-impl` = `Samsung RIL Preload` | `getprop` |
| The RIL | **Samsung's own `rild`** (`/vendor/bin/hw/rild`, init service `ril-daemon`, user `radio`, domain `u:r:rild:s0`, caps NET_ADMIN NET_RAW). Qualcomm's `qcrild`, `netmgrd` and `dataqti` are replaced by dummies (`vendor.samsung.rilchip.qcom.rc`: "Avoid running ril-daemon services on qualcomm model") | `su -c 'cat /vendor/etc/init/vendor.samsung.rild.rc /vendor/etc/init/vendor.samsung.rilchip.qcom.rc'`, `ps -A -o PID,USER,LABEL,NAME` |
| Radio HALs (AIDL, served by rild) | `android.hardware.radio.{data,messaging,modem,network,sim,voice}.IRadio*/slot1` and `/slot2`, `radio.config.IRadioConfig/default`, `radio.sap.ISap/slot1,2`; all at **version 2** in the vendor manifest; Samsung's extensions `vendor.samsung.hardware.radio.{bridge,data,messaging,network,sim}.ISehRadio*/slot1,2` and `ISehRadioChannel/{imsd,imsd2,epdgd,epdgd2}` | `service list`, `su -c 'grep -A4 android.hardware.radio /vendor/etc/vintf/manifest*.xml'` |
| Root can find them | `service check android.hardware.radio.data.IRadioData/slot1`: found (as `u:r:ksu:s0`, Enforcing) | `su -c 'id -Z; service check ...'` |
| Other modem daemons (init) | `imsd` (IMS), `multiclientd`, `cass`, `qms`, `tlpd`, `adpl`, `ipacm` (+`ipacm-diag`), `shsusrd`, `diag-router`, `rmt_storage`, `tftp_server`, `pd-mapper` | `ps -A` |
| Telephony in zygote's world | `com.android.phone` (the framework's RIL client, DataNetworkController), `com.samsung.android.app.telephonyui`, `com.sec.epdg`, `com.sec.imsservice`, `.qtidataservices`, both LPAs | `ps -A` |
| Data interfaces | `rmnet_ipa0` (up) with `rmnet_data0..13` on it, all down now; `ril.data.intfprefix=rmnet_data` | `su -c 'ip -br link'`, `getprop` |
| Routing | netd's per-network table is 1000 + ifindex, named after the interface (`1044 wlan0`; wlan0's ifindex 44): what `oneios-net.sh` assumes. Default now: `1.1.1.1 via 192.168.1.1 dev wlan0 table wlan0` | `su -c 'cat /data/misc/net/rt_tables; ip -4 route get 1.1.1.1'` |
| tun | `/dev/tun` and `/dev/net/tun` exist | `ls` |
| QRTR | the kernel has `AF_QIPCRTR` (`/proc/net/protocols`); the modem's QMI services are on it (`glink_modem`) [F for the socket family; I that rild is their client] | `cat /proc/net/protocols` |

## 2. What iOS 27 needs (24A446) [F unless marked]

Read in the image with `oneios-tool image apfs-ls|apfs-copy inputs/24A446/043-69487-662.dmg ...` and `strings`:

- `com.apple.CommCenter.plist` loads only with a device-tree `baseband` node (`_LimitLoadToDeviceTree`);
  `com.apple.CommCenter-noncellular.plist` (same label, same binary
  `/System/Library/Frameworks/CoreTelephony.framework/Support/CommCenter`, 40 MB) only without one. Our device tree
  leaves `baseband` out (`userland/config/device-iphone18,2.toml` `[adt.absent]`), so the non-cellular one runs. The
  cellular plist adds the Mach services `com.apple.CellularPlanDaemon.xpc` (eSIM plans) and `commcenter.carrierspace`.
- The cellular CommCenter wants a real Apple baseband: IOKit `AppleBaseband*` and `IOAppleConvergedIPCBBUserClient`
  (Apple's PCIe IPC to the modem), `AppleIPAppender` (the data path), `libQMIParserDynamic.dylib` (QMI),
  `libARI.dylib` (Apple's ARI protocol), `libBBUpdaterDynamic.dylib` (boots and personalises the baseband firmware),
  and makes `pdp_ip0..pdp_ip9` itself.
- iOSPlus10 measured the same on iOS 16 (`external/iOSPlus10/docs/laurel_sprout/cellular.md` 3, 9.1, after
  hackios-scion): a stub of one driver leaves CommCenter crashing on the other; no port has emulated Apple's QMUX +
  BBUpdater + activation. Their working route was a SpringBoard hook that feeds `STTelephonyStateProvider`'s
  ObjC readers (`subscriptionInfoForSlot:`, `isSIMPresentForSlot:`, ...) so Apple's own code draws bars, the
  operator and "No SIM" (iOS 16.7, built, not booted there either). [U] whether those classes and selectors are
  unchanged in 24A446's shared cache (`oneios-tool sym` can answer it).

## 3. What a session does to Android's telephony [F: plan-ios-first-session.md 1, oneos/interface.md 4]

Every session (hosted and takeover) stops zygote: **`com.android.phone` and system_server die**, so nothing on the
Android side is a client of rild any more, nothing keeps a data call up, answers the modem's SIM or SMS
indications, or keeps IMS (VoLTE) registered (`com.sec.imsservice`, `com.sec.epdg` are zygote apps). rild, imsd and
the other modem daemons are init services and keep running; plan-ios-first-session.md classes them "not classified: do
not stop before a restart test beside One UI". At the return zygote starts `com.android.phone` again; it calls
`setResponseFunctions` on every IRadio HAL and reads the state anew [I: AOSP's RIL client does this on start].

[U] what Samsung's rild does with a data call when its client dies: keeps it (the rmnet route and netd's table stay,
since netd keeps running and nothing tells it otherwise), or deactivates it. This decides stage 1 below.

## 4. Item 1: mobile data for iOS

| Option | What | Verdict |
|---|---|---|
| (a) `pdp_ip0` through CommCenter | an Apple-style cellular interface | **No**: needs the cellular CommCenter and so the Apple baseband stack of section 2 [I: months, no reference] |
| (b) `wifi=cell` (exists) | iOS's en0 is a made-up joined open network "OneiOS uplink"; its frames go to a tap; `oneios-net.sh` NATs the tap to the phone's default network, rmnet included | **First.** Built, host-tested, never run on the phone. Cost: in that mode iOS has no real Wi-Fi (the Wi-Fi bridge does not run), and iOS believes it is on Wi-Fi (no cellular icon, no data-saving logic) |
| (c) a second plain Ethernet `en1` | a second virtio-net device without the 802.11 subclass (UniXNU-droidvm's `DroidVMVirtioEthernet`), backed by the same tap + NAT, beside the real Wi-Fi on en0 | **Second.** configd takes an Ethernet service with DHCP from the bridge; [U] its service order against en0 (iOS ranks Ethernet above Wi-Fi [I]): the bridge would hold en1's link down while en0 is joined. Needs a guest kernel archive change and a device-tree node [E 3-5] |

What (b) needs on the Android side, in order of risk:
1. A data call up at the switch: mobile data on in One UI and the SIM's network the default (no Wi-Fi joined), so
   `ip -4 route get 1.1.1.1` names `rmnet_dataN`. `onecell` says so in one line before the switch (section 9).
2. **The call surviving zygote's stop** [U]. If rild tears it down, the fix is our own IRadio client (stage 3): the
   same static AIDL client the Wi-Fi bridge uses for the supplicant (`runtime/bridges/hal/aidl.rs`, `binder.rs`;
   callbacks from a vendor HAL into our `ksu` process are proven by the Wi-Fi join of 2026-11-12,
   [hardware.md](hardware.md) 3) calling `IRadioData.setupDataCall` with the APN One UI used, then giving the
   interface the address and routes from `SetupDataCallResult` (the framework's job on Android).
3. `oneios-net.sh up` with the rmnet uplink: the rules use netd's table of the uplink, `iptables` MASQUERADE. rmnet
   is raw IP (no Ethernet header) [F: `ip -br link` shows no address]; NAT does not care.
4. IPv6-only carriers (464XLAT, `v4-rmnet_data*` clat): netd's clatd is started by the framework, which is gone [I];
   the IPv4 NAT then has no IPv4 uplink. [U] on the owner's carrier; `onecell` treats `v4-rmnet*` as cellular.

## 5. Item 2: SIM status, SIM control, SMS, calls

- **A QMI proxy to iOS's CommCenter: no.** CommCenter speaks Apple QMUX over its own PCIe IPC plus ARI and the
  BBUpdater boot (section 2); Samsung's rild already owns the modem's QMI clients, and a second raw QMI client would
  fight it. [E: months; not planned]
- **Android's IRadio AIDL as the source: yes, feasible.** In a session nobody else is rild's client, so a bridge in
  xnuhost (or a helper) can `setResponseFunctions` on `IRadioSim`, `IRadioNetwork`, `IRadioModem` slot1/2 and read:
  card status (`getIccCardStatus`), registration and operator (`getDataRegistrationState`, `getOperator`), signal
  (`getSignalStrength`), with unsolicited indications for changes. [I] Samsung's `ISehRadio*` are not needed for this.
- **iOS side for the status:** the SpringBoard hook route of section 2 (bars, operator, No SIM / Locked / No
  Service), fed by a small guest device or sysctl as iOSPlus10's `kern.laurel_cell_state`. Settings' Cellular pane
  reads CommCenter's XPC and stays empty [I]. [E 5-8 for status bar + host tests, after the 24A446 selector check]
- **SIM PIN unlock / SIM on-off:** `IRadioSim.supplyIccPinForApp`, `setUiccSubscription` exist; an iOS UI for them
  does not (CommCenter's). Feasible only as an `oneios-tool`/app action, not in iOS's Settings. [E 2 after status]
- **SMS:** `IRadioMessaging` gives received PDUs (`newSms`, which must be acknowledged with
  `acknowledgeLastIncomingGsmSms` or the network re-sends) and `sendSms`. Showing them in iOS's Messages needs IMCore
  /CommCenter: not feasible. Realistic: the bridge acknowledges and stores SMS during a session so none is lost, and
  One UI's Messages gets them at the return [I: needs writing to telephony's provider; E 4-6]. **Risk today:** an
  SMS that arrives during a session is not acknowledged by anyone [I]; whether the network re-delivers it after the
  return is [U].
- **Calls:** voice needs IMS (VoLTE/VoNR, `imsd` + `com.sec.imsservice`, gone in a session) or CS fallback,
  plus the modem's audio path (AudioReach voice graph) and CallKit-less iOS UI. **Not feasible** in this design.
  Incoming calls during a session are missed [I]; One UI shows them after the return only if the network leaves a
  missed-call notice.

## 6. Item 3: eSIM

- Android: `EuiccManager` (system_server) + the LPA (`com.samsung.euicc`) talk to the eUICC through the framework's
  `UiccController` over `IRadioSim` APDU channels. All of it is in zygote's world: in a session there is no LPA.
- iOS: eSIM plans live in the cellular CommCenter (`CellularPlanDaemon.xpc`) and Apple's carrier/entitlement
  servers (activation, carrier bundles). **Not feasible**: no baseband path to the eUICC, and Apple's activation and
  entitlements are Apple's and the carrier's.
- **Realistic:** manage eSIM profiles in One UI before the switch (enable the profile; it becomes `READY` in a
  slot), and let iOS see the active line through the status of section 5. `onecell` counts stored and active eSIM
  profiles (never their ICCIDs) so `phone sim` can say "6 eSIM profiles stored, none active" before a switch.

## 7. Item 4: the IMEI in iOS

Another helper adds the config keys and `oneios-tool phone identity imei --from-phone` (the device identity,
[userland.md](userland.md)). Nothing cellular depends on it; iOS shows it in About without a baseband [I].

## 8. The staged plan (smallest useful first)

| Stage | What | Needs | [E] |
|---|---|---|---|
| 0 (done here) | `onecell`: the SIM / registration / data / uplink line and the `wifi=cell` verdict, from Android's text | host tests | done |
| 1 | Wire it: `oneios-tool phone sim` (runs `getprop`, `dumpsys telephony.registry`, `dumpsys isub`, `ip -4 route get 1.1.1.1` as root, prints `onecell::Snapshot::summary`) and a `cell:` line from xnuhost at session start with `wifi=cell`. Then the first phone session with a SIM, mobile data on, Wi-Fi off, `wifi=cell`: proof lines `cell: ... wifi=cell: over mobile data (rmnet_dataN, SIM1 LTE)`, `oneios-net: up: oneios0 192.168.77.1/24 -> rmnet_dataN`, iOS's DHCP lines, Safari loads a page | a SIM in the phone (none today), the owner's go for a session | 1-2 |
| 2 | If the call dies with `com.android.phone` (stage 1's log): an IRadioData client in xnuhost (`hal::aidl`), setupDataCall with One UI's APN (read from the telephony provider before the switch), address and routes from the result, deactivate at SIGTERM | stage 1's answer | 5-8 |
| 3 | `en1` plain Ethernet beside the real Wi-Fi (option c), link held down while en0 is joined | a hosted kernel archive change, device-tree node | 3-5 |
| 4 | IRadioSim/Network status bridge + the SpringBoard status hook (bars, operator, No SIM) | 24A446 selector check; a SpringBoard tweak in the image hook | 5-8 |
| 5 | SMS kept during a session (acknowledge + store, hand to One UI at the return) | stage 4's IRadio client | 4-6 |
| never (this design) | iOS calls, iOS Messages SMS, iOS eSIM install, carrier activation, Apple QMUX emulation | Apple's baseband stack | - |

## 9. What is built: `runtime/bridges/cell` (`onecell`)

A library, no dependency and no I/O, so `oneios-tool` (a path dependency, as `oneios-switches`) and xnuhost can both
use it. Inputs are Android's own text; ICCID, IMSI, numbers, cell identities and emergency numbers are never kept
(a test checks that none of the made-up ones in the fixtures reaches the result).

| Module | Reads | Keeps |
|---|---|---|
| `props` | `getprop` | SIM state per slot, baseband, multi-SIM mode, `ril.data.intfprefix`, airplane mode |
| `registry` | `dumpsys telephony.registry` (the state block; `local logs:` is not read) | per slot: voice/data registration, data connection, data RAT, operator short name, mobile data switch, in a call; `mActiveDataSubId`, `mRadioPowerState` |
| `isub` | `dumpsys isub` | modem count, active subscriptions (slot, eSIM or not), stored and eSIM counts of the service's own list (the database section repeats every record: 32 lines for 16 on the owner's phone), data sub ids, `Euicc enabled` |
| `uplink` | `ip -4 route get 1.1.1.1` | the default network's interface and table; Wi-Fi, cellular (`rmnet*`, the prefix property, `ccmni*`, `seth_*`, `v4-rmnet*`) or other |
| `lib` | all four | `Snapshot::summary()` (one `cell:` line), `Snapshot::cell_uplink()` (mobile data / Wi-Fi / other / none with the most basic reason first: airplane, radio off, no SIM, locked, not registered, data switched off) |

Tests: `cargo test --manifest-path runtime/bridges/cell/Cargo.toml` (Linux, 2026-12-05): 7 pass, clippy clean.
Fixtures: the owner's phone's `getprop` radio lines, `telephony.registry` state block (cell identity, emergency
number and call quality lines cut) and route, read 2026-12-05; a made-up `isub` dump of the same shape; a made-up
phone on an active eSIM over `rmnet_data2`. On the live phone's text (2026-12-05) it prints:

```
cell: SIM1 absent; SIM2 absent (dsds); radio on; subscriptions 0 active (0 eSIM), 16 stored (6 eSIM profiles);
default network wlan0; wifi=cell: over One UI's Wi-Fi (wlan0), not mobile data; baseband S928BXXS6EZJ1
```

Not wired yet: the crate is its own workspace (an empty `[workspace]` table in its `Cargo.toml`). Wiring: add
`"bridges/cell"` to `runtime/Cargo.toml`'s `members` and remove that table; then `onecell = { path =
"../../runtime/bridges/cell" }` in `tools/oneios-tool` for `phone sim` (stage 1).

## 10. Risks and rules

- **The way back to One UI.** Nothing here stops, restarts or reconfigures rild, imsd or the modem; no raw QMI. A
  future IRadio client calls only what `com.android.phone` itself calls, deactivates its own data calls at SIGTERM,
  and after a SIGKILL `com.android.phone`'s restart takes the HALs back (`setResponseFunctions` replaces ours [I]).
  `oneios-net.sh down` removes only its own rules (by selector) and must run at the return as today.
- **A modem crash.** On this SoC a modem subsystem restart is the kernel's and rild's to handle; it does not take
  Wi-Fi down here (WCN785x is a separate chip) [I]. A wrong IRadio call could still drop service until rild recovers.
- **SELinux** stays Enforcing, no policy change: root's lookups of the radio HALs work [F]; rild's callbacks into
  `ksu` [I: proven for the supplicant's]. If they are refused the IRadio client logs a line naming SELinux, as the
  supplicant client does.
- **The side keys rule** is untouched: nothing here reads input. No realtime thread, no `/sys/power`, no reboot.
- **Private data.** `dumpsys isub` and `telephony.registry` hold ICCIDs, IMSIs, numbers and cell identities: tools
  print counts and states only; no such dump goes into the repo or a log.
- **Doc to correct:** [hardware.md](hardware.md) 3 "Mobile data (rmnet) as the uplink: not with this design (no NAT);
  not planned" predates `wifi=cell` (which does exactly that through NAT); it should point here.
