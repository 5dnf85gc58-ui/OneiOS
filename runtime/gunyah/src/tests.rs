// SPDX-License-Identifier: MIT
//! Host unit tests for `oneios-gunyah`: CLI/ABI 1 parsing, layered config, S24 Ultra locked refusal,
//! unlocked S25 Ultra `CrosvmPlan`, hugepage reserve capping, Format 1 image validation, and
//! event-driven dry-run lifecycle + `return.request` teardown (zero `sleep`).

use crate::config::{parse_cli, Command, GunyahGpu, RunMode, RunnerConfig, VmBackend};
use crate::crosvm::{build_plan, parse_cpu_list_count, resolve_vcpus, ResolvedGpu};
use crate::imageset;
use crate::session::{run_session, StopReason};
use crate::{EXIT_OK, EXIT_REFUSED};
use onebridges::hw::gunyah::probe;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("oneios-gunyah-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    fn at(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }

    fn put(&self, rel: &str, data: impl AsRef<[u8]>) -> String {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&p, data).expect("write test file");
        p.to_string_lossy().into_owned()
    }

    fn put_exec(&self, rel: &str, data: impl AsRef<[u8]>) -> String {
        let p = self.put(rel, data);
        let mut perms = fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&p, perms).unwrap();
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn s(slice: &[&str]) -> Vec<String> {
    slice.iter().map(|v| (*v).to_owned()).collect()
}

fn seed_format1_image(tmp: &TempDir, prefix: &str, with_data_img: bool) -> String {
    let dir = tmp.at(prefix);
    tmp.put(&format!("{prefix}/manifest.json"), "{\"format\": 1, \"name\": \"oneios-image\", \"files\": []}\n");
    tmp.put(&format!("{prefix}/kernel.kc"), b"fake-kc");
    tmp.put(&format!("{prefix}/os.img"), b"os");
    tmp.put(&format!("{prefix}/systemos.img"), b"sys");
    tmp.put(&format!("{prefix}/app.img"), b"app");
    if with_data_img {
        tmp.put(&format!("{prefix}/data.img"), b"data");
    } else {
        tmp.put(&format!("{prefix}/data.seed"), b"seed");
    }
    dir
}

fn seed_unlocked_s25u(tmp: &TempDir, root_name: &str, buddy_order9: u64, buddy_order10: u64) -> (String, String) {
    let props = tmp.put(
        "s25u.props",
        "[ro.product.model]: [SM-S938B]\n\
         [ro.product.device]: [pa3q]\n\
         [ro.board.platform]: [sun]\n\
         [ro.soc.model]: [SM8750]\n\
         [ro.boot.flash.locked]: [0]\n\
         [ro.boot.verifiedbootstate]: [orange]\n",
    );
    let root = tmp.at(root_name);
    tmp.put(&format!("{root_name}/dev/gunyah"), b"");
    tmp.put(&format!("{root_name}/dev/gunyah_share"), b"");
    tmp.put(&format!("{root_name}/dev/gh_unmovable"), b"");
    tmp.put(&format!("{root_name}/dev/udmabuf"), b"");
    tmp.put(&format!("{root_name}/sys/devices/system/cpu/online"), "0-7\n");
    tmp.put(&format!("{root_name}/proc/version"), "Linux version 6.6.66-android15-8 #1 SMP\n");
    tmp.put(
        &format!("{root_name}/proc/modules"),
        "gunyah_loader 16384 0 - Live 0x0\n\
         gunyah_host_share 16384 0 - Live 0x0\n\
         udmabuf 16384 0 - Live 0x0\n\
         msm_kgsl 524288 1 - Live 0x0\n",
    );
    tmp.put(
        &format!("{root_name}/proc/buddyinfo"),
        format!("Node 0, zone   Normal   1 1 1 1 1 1 1 1 1 {buddy_order9} {buddy_order10}\n"),
    );
    tmp.put(
        &format!("{root_name}/proc/meminfo"),
        "MemTotal:       12582912 kB\nMemAvailable:    9437184 kB\nHugePages_Free:        0\nHugepagesize:       2048 kB\n",
    );
    tmp.put_exec(&format!("{root_name}/data/local/tmp/crosvm_out/crosvm"), b"#!/bin/sh\n");
    (props, root)
}

#[test]
fn cli_session_abi1_direct_and_env_parsing() {
    let tmp = TempDir::new("cli-abi1");
    let img = seed_format1_image(&tmp, "stage/image", true);
    let data = tmp.at("stage/data");
    let runtime = tmp.at("stage/runtime");
    let session = tmp.at("stage/session");

    let mut env = HashMap::new();
    env.insert("ONEIOS_SESSION_ABI", "1".to_owned());
    env.insert("ONEIOS_MODE", "hosted".to_owned());
    env.insert("ONEIOS_RUNTIME", runtime.clone());
    env.insert("ONEIOS_IMAGE", img.clone());
    env.insert("ONEIOS_DATA", data.clone());
    env.insert("ONEIOS_SESSION", session.clone());

    let argv = s(&[
        "oneios-gunyah",
        "--session-abi",
        "1",
        "--mode",
        "takeover",
        "--set",
        "gunyah-vcpus=6",
        "--set",
        "gunyah-dry-run=1",
    ]);
    let cmd = parse_cli(&argv, |k| env.get(k).cloned()).unwrap();
    let Command::Run(cfg) = cmd else { panic!("expected Run command") };
    assert_eq!(cfg.session_abi, 1);
    assert_eq!(cfg.mode, RunMode::Takeover);
    assert_eq!(cfg.image, img);
    assert_eq!(cfg.data, data);
    assert_eq!(cfg.runtime, runtime);
    assert_eq!(cfg.session, session);
    assert_eq!(cfg.vcpus, Some(6));
    assert!(cfg.dry_run);

    // Unsupported session ABI 2 must be refused.
    let bad = parse_cli(&s(&["oneios-gunyah", "--session-abi", "2", "--image", &img]), |_| None);
    assert!(bad.is_err());
    assert!(bad.unwrap_err().message.contains("session ABI 2"));
}

#[test]
fn cli_probe_and_check_subcommands() {
    let tmp = TempDir::new("cli-sub");
    let img = seed_format1_image(&tmp, "img", true);
    let props = tmp.put("p.props", "[ro.product.model]: [SM-S938B]\n");
    let root = tmp.at("root");

    let cmd = parse_cli(
        &s(&[
            "oneios-gunyah",
            "probe",
            "--json",
            "--host-device",
            "galaxy-s25-ultra",
            "--host-props",
            &props,
            "--host-root",
            &root,
        ]),
        |_| None,
    )
    .unwrap();
    let Command::Probe { json, opts } = cmd else { panic!("expected Probe") };
    assert!(json);
    assert_eq!(opts.host_device, "galaxy-s25-ultra");
    assert_eq!(opts.host_props, props);
    assert_eq!(opts.host_root, root);

    let cmd =
        parse_cli(&s(&["oneios-gunyah", "check", "--image", &img, "--set", "gunyah-gpu=none"]), |_| None).unwrap();
    let Command::Check(cfg) = cmd else { panic!("expected Check") };
    assert_eq!(cfg.image, img);
    assert_eq!(cfg.gpu, GunyahGpu::None);
}

#[test]
fn layered_config_precedence_and_xnuhost_key_tolerance() {
    let tmp = TempDir::new("conf-layers");
    let img = seed_format1_image(&tmp, "stage/image", true);
    let data = tmp.at("stage/data");
    fs::create_dir_all(&data).unwrap();

    // Layer 1: image/xnuhost.conf (lowest)
    tmp.put(
        "stage/image/xnuhost.conf",
        "# shared xnuhost keys must be tolerated\n\
         gpu=auto\n\
         pen=auto\n\
         vm-backend=xnuhost\n\
         gunyah-mem-mib=2048\n\
         gunyah-vcpus=2\n\
         gunyah-gpu=none\n\
         ram-session-reserve=1024M\n",
    );
    // Layer 2: image/overlay/userland/xnuhost.conf
    tmp.put("stage/image/overlay/userland/xnuhost.conf", "gunyah-mem-mib=3072\ngunyah-vcpus=4\n");
    // Layer 3: <stage>/config/xnuhost.conf (mutable user config)
    tmp.put(
        "stage/config/xnuhost.conf",
        "vm-backend=gunyah\ngunyah-mem-mib=4096\ngunyah-gpu=share\nram-session-reserve=1536M\n",
    );

    // Layer 4: CLI `--set` wins over all config files.
    let argv = s(&["oneios-gunyah", "check", "--image", &img, "--data", &data, "--set", "gunyah-vcpus=6"]);
    let Command::Check(cfg) = parse_cli(&argv, |_| None).unwrap() else { panic!("expected Check") };
    assert_eq!(cfg.vm_backend, VmBackend::Gunyah);
    assert_eq!(cfg.mem_mib, Some(4096));
    assert_eq!(cfg.vcpus, Some(6));
    assert_eq!(cfg.gpu, GunyahGpu::Share);
    assert_eq!(cfg.ram_session_reserve, 1536 << 20);
    assert!(cfg.warnings.is_empty(), "known xnuhost keys should not warn: {:?}", cfg.warnings);

    // Invalid value on a gunyah key in config fails fast.
    tmp.put("stage/config/xnuhost.conf", "gunyah-vcpus=99\n");
    let err = parse_cli(&argv, |_| None).unwrap_err();
    assert!(err.message.contains("bad gunyah-vcpus"));
}

#[test]
fn s24_ultra_locked_refused_with_exit_2() {
    let tmp = TempDir::new("s24u-refused");
    let img_dir = seed_format1_image(&tmp, "stage/image", true);
    let props = tmp.put(
        "s24u.props",
        "[ro.product.model]: [SM-S928B]\n\
         [ro.product.device]: [e3q]\n\
         [ro.board.platform]: [pineapple]\n\
         [ro.soc.model]: [SM8650]\n\
         [ro.boot.flash.locked]: [1]\n\
         [ro.boot.verifiedbootstate]: [green]\n",
    );
    let root = tmp.at("root");
    tmp.put("root/dev/gunyah", b"");
    tmp.put("root/proc/version", "Linux version 6.1.115-android14-11 #1 SMP\n");

    let mut cfg =
        RunnerConfig { image: img_dir.clone(), host_props: props, host_root: root, ..RunnerConfig::default() };
    cfg.load_layered().unwrap();

    let p = probe(&cfg.probe_options()).unwrap();
    let img = imageset::validate(&cfg.image, &cfg.data, cfg.kernel.as_deref()).unwrap();

    // Default (force=false, dry_run=false) MUST refuse locked S24 Ultra with EXIT_REFUSED.
    let err = build_plan(&cfg, &p, &img).unwrap_err();
    assert_eq!(err.code, EXIT_REFUSED);
    assert!(err.reason.contains("VM_AUTH_IMAGE error 6"));
    assert!(err.reason.contains("xnuhost"));

    // Even gunyah-force=1 without dry-run MUST refuse live execution on locked firmware.
    cfg.force = true;
    let err = build_plan(&cfg, &p, &img).unwrap_err();
    assert_eq!(err.code, EXIT_REFUSED);
    assert!(err.reason.contains("VM_AUTH_IMAGE error 6"));

    // With BOTH force=1 AND dry-run=1, a dry-run plan is permitted with a warning.
    cfg.dry_run = true;
    let plan = build_plan(&cfg, &p, &img).unwrap();
    assert!(plan.warnings.iter().any(|w| w.contains("locked firmware")));
}

#[test]
fn ready_unlocked_s25u_crosvm_plan() {
    let tmp = TempDir::new("s25u-plan");
    let img_dir = seed_format1_image(&tmp, "stage/image", true);
    let session_dir = tmp.at("stage/session");
    let dtb = tmp.put("extra.dtb", b"dtb");
    // 2000 order-9 (4000 MiB) + 500 order-10 (2000 MiB) = 6000 MiB total 2M
    let (props, root) = seed_unlocked_s25u(&tmp, "root", 2000, 500);

    let cfg = RunnerConfig {
        image: img_dir.clone(),
        session: session_dir.clone(),
        host_props: props,
        host_root: root,
        dtb: Some(dtb.clone()),
        params: Some("serial=3 debug=0x8".to_owned()),
        ..RunnerConfig::default()
    };
    let p = probe(&cfg.probe_options()).unwrap();
    let img = imageset::validate(&cfg.image, &cfg.data, cfg.kernel.as_deref()).unwrap();
    let plan = build_plan(&cfg, &p, &img).unwrap();

    // 6000 MiB - 1536 MiB reserve = 4464 MiB
    assert_eq!(plan.mem_mib, 4464);
    assert_eq!(plan.vcpus, 8);
    assert_eq!(plan.gpu, ResolvedGpu::Share);
    assert_eq!(plan.args[0], "run");
    assert!(plan.args.windows(2).any(|w| w == ["--hypervisor", "gunyah"]));
    assert!(plan.args.windows(2).any(|w| w == ["--mem", "4464"]));
    assert!(plan.args.windows(2).any(|w| w == ["--cpus", "8"]));
    assert!(plan.args.windows(2).any(|w| w == ["--socket", &format!("{session_dir}/crosvm.sock")]));
    assert!(
        plan.args
            .iter()
            .any(|a| a
                == &format!("type=file,path={session_dir}/gunyah-console.log,hardware=virtio-console,console=true"))
    );
    assert!(plan.args.iter().any(|a| a == &format!("path={img_dir}/os.img,ro=true")));
    assert!(plan.args.iter().any(|a| a == &format!("path={img_dir}/systemos.img,ro=true")));
    assert!(plan.args.iter().any(|a| a == &format!("path={img_dir}/app.img,ro=true")));
    assert!(plan.args.iter().any(|a| a == &format!("path={img_dir}/data.img,ro=false")));
    assert!(plan.args.windows(2).any(|w| w[0] == "--gpu" && w[1].contains("udmabuf=true")));
    assert!(plan.args.windows(2).any(|w| w == ["--device-tree-overlay", &dtb]));
    assert!(plan.args.windows(2).any(|w| w == ["--params", "serial=3 debug=0x8"]));
    assert_eq!(plan.args.last().map(String::as_str), Some(format!("{img_dir}/kernel.kc").as_str()));

    let formatted = plan.format_plan();
    assert!(formatted.contains("oneios-gunyah: plan: mem=4464 MiB vcpus=8 gpu=share"));
    assert!(formatted.contains("--hypervisor gunyah"));
}

#[test]
fn hugepage_reserve_capping_auto_and_explicit() {
    let tmp = TempDir::new("hp-cap");
    let img_dir = seed_format1_image(&tmp, "stage/image", true);
    // 1500 order-9 = 3000 MiB total 2M; reserve 1536 MiB -> budget 1464 MiB
    let (props, root) = seed_unlocked_s25u(&tmp, "root", 1500, 0);

    // Auto picks exact 1464 MiB (2 MiB aligned).
    let mut cfg = RunnerConfig {
        image: img_dir.clone(),
        host_props: props.clone(),
        host_root: root.clone(),
        ram_session_reserve: 1536 << 20,
        ..RunnerConfig::default()
    };
    let p = probe(&cfg.probe_options()).unwrap();
    let img = imageset::validate(&cfg.image, &cfg.data, None).unwrap();
    let plan = build_plan(&cfg, &p, &img).unwrap();
    assert_eq!(plan.mem_mib, 1464);

    // Explicit gunyah-mem-mib=4096 is capped down to 1464 MiB with a warning to preserve way-back headroom.
    cfg.mem_mib = Some(4096);
    let plan = build_plan(&cfg, &p, &img).unwrap();
    assert_eq!(plan.mem_mib, 1464);
    assert!(plan.warnings.iter().any(|w| w.contains("capped to 1464 MiB")));

    // Reserve leaving < 512 MiB is refused with EXIT_REFUSED.
    cfg.mem_mib = None;
    cfg.ram_session_reserve = 2800 << 20; // 3000 - 2800 = 200 MiB < 512 MiB
    let err = build_plan(&cfg, &p, &img).unwrap_err();
    assert_eq!(err.code, EXIT_REFUSED);
    assert!(err.reason.contains("ram-session-reserve"));
}

#[test]
fn vcpu_auto_parsing_and_cap() {
    assert_eq!(parse_cpu_list_count("0-7"), Some(8));
    assert_eq!(parse_cpu_list_count("0-3,6-7"), Some(6));
    assert_eq!(parse_cpu_list_count("0"), Some(1));
    assert_eq!(parse_cpu_list_count("0-15"), Some(16));
    assert_eq!(parse_cpu_list_count("7-3"), None);

    let tmp = TempDir::new("vcpus");
    let root = tmp.at("root");
    tmp.put("root/sys/devices/system/cpu/online", "0-11\n");
    let cfg = RunnerConfig { host_root: root, ..RunnerConfig::default() };
    assert_eq!(resolve_vcpus(&cfg), 8); // capped at MAX_VCPUS = 8

    let cfg_explicit = RunnerConfig { vcpus: Some(4), ..RunnerConfig::default() };
    assert_eq!(resolve_vcpus(&cfg_explicit), 4);
}

#[test]
fn missing_image_files_and_path_traversal_refused() {
    let tmp = TempDir::new("img-refuse");
    let img_dir = seed_format1_image(&tmp, "good", true);
    assert!(imageset::validate(&img_dir, "", None).is_ok());

    // Missing os.img
    fs::remove_file(format!("{img_dir}/os.img")).unwrap();
    let err = imageset::validate(&img_dir, "", None).unwrap_err();
    assert!(err.contains("os.img"));

    // Wrong manifest format (format: 2)
    let bad_fmt = seed_format1_image(&tmp, "badfmt", true);
    tmp.put("badfmt/manifest.json", "{\"format\": 2, \"files\": []}\n");
    let err = imageset::validate(&bad_fmt, "", None).unwrap_err();
    assert!(err.contains("unsupported image format"));

    // Missing both data.img and data.seed
    let no_data = seed_format1_image(&tmp, "nodata", true);
    fs::remove_file(format!("{no_data}/data.img")).unwrap();
    let err = imageset::validate(&no_data, "", None).unwrap_err();
    assert!(err.contains("missing writable data image"));

    // Path traversal rejected
    let err = imageset::validate("/tmp/../etc", "", None).unwrap_err();
    assert!(err.contains("unsafe --image path"));
}

#[test]
fn data_seed_fallback_and_custom_kernel() {
    let tmp = TempDir::new("img-seed");
    let img_dir = seed_format1_image(&tmp, "stage/image", false);
    let data_dir = tmp.at("stage/data");
    let custom_k = tmp.put("custom.kc", b"custom");

    let v = imageset::validate(&img_dir, &data_dir, Some(&custom_k)).unwrap();
    assert_eq!(v.kernel, custom_k);
    assert_eq!(v.data_img, format!("{data_dir}/data.img"));
    assert_eq!(v.data_seed.as_deref(), Some(format!("{img_dir}/data.seed").as_str()));
}

#[test]
fn gpu_mode_none_and_missing_share_refusal() {
    let tmp = TempDir::new("gpu-modes");
    let img_dir = seed_format1_image(&tmp, "stage/image", true);
    let (props, root) = seed_unlocked_s25u(&tmp, "root", 2000, 0);

    // Explicit gunyah-gpu=none omits --gpu even when /dev/gunyah_share exists.
    let mut cfg = RunnerConfig {
        image: img_dir.clone(),
        host_props: props.clone(),
        host_root: root.clone(),
        gpu: GunyahGpu::None,
        ..RunnerConfig::default()
    };
    let p = probe(&cfg.probe_options()).unwrap();
    let img = imageset::validate(&cfg.image, "", None).unwrap();
    let plan = build_plan(&cfg, &p, &img).unwrap();
    assert_eq!(plan.gpu, ResolvedGpu::None);
    assert!(!plan.args.iter().any(|a| a == "--gpu"));

    // Remove /dev/gunyah_share while requesting gunyah-gpu=share -> refused with EXIT_REFUSED.
    fs::remove_file(format!("{root}/dev/gunyah_share")).unwrap();
    cfg.gpu = GunyahGpu::Share;
    let p = probe(&cfg.probe_options()).unwrap();
    let err = build_plan(&cfg, &p, &img).unwrap_err();
    assert_eq!(err.code, EXIT_REFUSED);
    assert!(err.reason.contains("/dev/gunyah_share"));
}

/// Event-driven helper (zero `sleep`) waiting via `inotify` for `target` file to appear in `dir`.
fn wait_for_file_event_driven(dir: &str, target: &Path) {
    // SAFETY: `inotify_init1` takes flag bits only.
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    assert!(raw >= 0, "inotify_init1 failed");
    // SAFETY: newly allocated fd owned here.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let cdir = CString::new(dir).unwrap();
    let mask = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE;
    // SAFETY: valid inotify fd and NUL-terminated path.
    let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), cdir.as_ptr(), mask) };
    assert!(wd >= 0, "inotify_add_watch failed");

    let mut buf = [0u8; 4096];
    while !target.exists() {
        let mut pfd = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: valid pollfd, bounded 5s safety timeout for test runner.
        let rc = unsafe { libc::poll(&mut pfd, 1, 5000) };
        assert!(rc > 0, "timed out waiting for {}", target.display());
        // SAFETY: reading inotify events into valid buffer.
        let _ = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
    }
}

#[test]
fn dry_run_lifecycle_and_return_request_teardown() {
    let tmp = TempDir::new("dryrun-life");
    let img_dir = seed_format1_image(&tmp, "stage/image", true);
    let session_dir = tmp.at("stage/session");
    fs::create_dir_all(&session_dir).unwrap();
    let (props, root) = seed_unlocked_s25u(&tmp, "root", 2000, 0);

    let cfg = RunnerConfig {
        image: img_dir.clone(),
        session: session_dir.clone(),
        host_props: props,
        host_root: root,
        dry_run: true,
        ..RunnerConfig::default()
    };
    let p = probe(&cfg.probe_options()).unwrap();
    let img = imageset::validate(&cfg.image, "", None).unwrap();
    let plan = build_plan(&cfg, &p, &img).unwrap();

    // Seed a dummy stale socket file to verify cleanup removes `crosvm.sock` on teardown.
    fs::write(&plan.socket_path, b"").unwrap();

    let session_for_bg = session_dir.clone();
    let plan_for_bg = plan.clone();
    let handle = thread::spawn(move || run_session(&plan_for_bg, &session_for_bg, true));

    // Wait event-driven (inotify + poll, zero sleep) until `<session>/ready` is atomically published.
    let ready_path = Path::new(&session_dir).join("ready");
    wait_for_file_event_driven(&session_dir, &ready_path);

    let pid_path = Path::new(&session_dir).join("gunyah.pid");
    assert!(pid_path.exists(), "gunyah.pid must exist while session is running");
    assert_eq!(fs::read_to_string(&ready_path).unwrap(), "dry-run\n");

    // Trigger Session ABI 1 return via `<session>/return.request`.
    fs::write(Path::new(&session_dir).join("return.request"), b"test return\n").unwrap();

    let outcome = handle.join().expect("session thread").expect("run_session ok");
    assert_eq!(outcome.stop_reason, StopReason::ReturnRequest);
    assert_eq!(outcome.exit_code, EXIT_OK);
    assert!(outcome.plan_text.contains("--hypervisor gunyah"));
    assert!(!pid_path.exists(), "gunyah.pid must be removed on teardown");
    assert!(!Path::new(&plan.socket_path).exists(), "crosvm.sock must be removed on teardown");
}
