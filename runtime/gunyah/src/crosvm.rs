// SPDX-License-Identifier: MIT
//! Pure, host-testable `crosvm` command planner and strict preflight safety gate for Qualcomm Gunyah.

use crate::config::{GunyahGpu, RunnerConfig, MAX_VCPUS, MIN_MEM_MIB};
use crate::imageset::ValidatedImageSet;
use crate::EXIT_REFUSED;
use onebridges::hw::gunyah::{GunyahProbe, GunyahVerdict, LOCKED_FIRMWARE_MSG};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use xh_core::fs as xfs;

/// Upper cap for auto-sized Gunyah VM memory (12 GiB, matching iPhone18,2 DRAM).
const AUTO_MEM_MAX_MIB: u64 = 12288;

/// Resolved GPU configuration for the `crosvm` command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedGpu {
    Share,
    None,
}

impl ResolvedGpu {
    pub fn as_str(self) -> &'static str {
        match self {
            ResolvedGpu::Share => "share",
            ResolvedGpu::None => "none",
        }
    }
}

/// Preflight refusal with exit code (`EXIT_REFUSED = 2`) and diagnostic message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreflightError {
    pub code: i32,
    pub reason: String,
}

impl PreflightError {
    pub fn refused(reason: impl Into<String>) -> Self {
        PreflightError { code: EXIT_REFUSED, reason: reason.into() }
    }
}

/// Deterministic `crosvm run` launch plan produced by [`build_plan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrosvmPlan {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub mem_mib: u64,
    pub vcpus: u32,
    pub gpu: ResolvedGpu,
    pub socket_path: String,
    pub console_log: String,
    pub warnings: Vec<String>,
}

/// Runs strict preflight checks and constructs a deterministic `crosvm run` command plan.
pub fn build_plan(
    cfg: &RunnerConfig,
    probe: &GunyahProbe,
    img: &ValidatedImageSet,
) -> Result<CrosvmPlan, PreflightError> {
    let mut warnings = cfg.warnings.clone();
    let custom_crosvm = resolve_custom_crosvm(cfg.crosvm.as_deref())?;

    // 1. Strict preflight safety gate.
    match probe.verdict {
        GunyahVerdict::BlockedLockedFirmware => {
            if !(cfg.force && cfg.dry_run) {
                return Err(PreflightError::refused(format!("preflight refused: {LOCKED_FIRMWARE_MSG}")));
            }
            warnings.push(format!("forced dry-run override on locked firmware: {LOCKED_FIRMWARE_MSG}"));
        }
        GunyahVerdict::Unavailable => {
            if !cfg.force {
                return Err(PreflightError::refused(format!(
                    "preflight refused: {}; use xnuhost (default backend)",
                    probe.reason
                )));
            }
            warnings.push(format!("gunyah-force=1 overriding unavailable host: {}", probe.reason));
        }
        GunyahVerdict::NeedsModules => {
            if !cfg.force {
                return Err(PreflightError::refused(format!(
                    "preflight refused: {}; load required modules or use xnuhost",
                    probe.reason
                )));
            }
            warnings.push(format!("gunyah-force=1 overriding missing modules: {}", probe.reason));
        }
        GunyahVerdict::NeedsCrosvm => {
            if custom_crosvm.is_none() && !(cfg.force && cfg.dry_run) {
                return Err(PreflightError::refused(format!(
                    "preflight refused: {}; install crosvm or use xnuhost",
                    probe.reason
                )));
            }
            if custom_crosvm.is_none() {
                warnings.push("gunyah-force=1 dry-run: using placeholder crosvm binary path".to_owned());
            }
        }
        GunyahVerdict::LowHugepages => {
            if !cfg.force {
                return Err(PreflightError::refused(format!(
                    "preflight refused: {}; free 2 MiB hugepages or use xnuhost",
                    probe.reason
                )));
            }
            warnings.push(format!("gunyah-force=1 overriding low hugepage pool: {}", probe.reason));
        }
        GunyahVerdict::Ready => {}
    }

    let program = if let Some(p) = custom_crosvm {
        p
    } else if let Some(p) = probe.crosvm.path.as_ref().filter(|_| probe.crosvm.executable) {
        p.clone()
    } else if cfg.force && cfg.dry_run {
        "crosvm".to_owned()
    } else {
        return Err(PreflightError::refused("preflight refused: no executable crosvm binary available; use xnuhost"));
    };

    // 2. Guest RAM sizing bounded by 2 MiB hugepages minus ram-session-reserve (preserving way back to One UI).
    let mem_mib = resolve_mem_mib(cfg, probe, &mut warnings)?;

    // 3. vCPU count (auto from online host CPUs capped at 8).
    let vcpus = resolve_vcpus(cfg);

    // 4. GPU sharing flags.
    let share_ready = probe.devices.gunyah_share.present && probe.devices.udmabuf.present;
    let gpu = match cfg.gpu {
        GunyahGpu::None => ResolvedGpu::None,
        GunyahGpu::Auto => {
            if share_ready {
                ResolvedGpu::Share
            } else {
                ResolvedGpu::None
            }
        }
        GunyahGpu::Share => {
            if !share_ready {
                if !cfg.force {
                    return Err(PreflightError::refused(
                        "preflight refused: gunyah-gpu=share requires both /dev/gunyah_share and /dev/udmabuf",
                    ));
                }
                warnings
                    .push("gunyah-force=1: requesting GPU share without /dev/gunyah_share or /dev/udmabuf".to_owned());
            }
            ResolvedGpu::Share
        }
    };

    // 5. Session paths.
    let session_base = if cfg.session.is_empty() { "." } else { cfg.session.trim_end_matches('/') };
    let socket_path = format!("{session_base}/crosvm.sock");
    let console_log = format!("{session_base}/gunyah-console.log");

    // 6. Deterministic crosvm argv & env.
    let mut args = vec![
        "run".to_owned(),
        "--hypervisor".to_owned(),
        "gunyah".to_owned(),
        "--mem".to_owned(),
        mem_mib.to_string(),
        "--cpus".to_owned(),
        vcpus.to_string(),
        "--socket".to_owned(),
        socket_path.clone(),
        "--serial".to_owned(),
        format!("type=file,path={console_log},hardware=virtio-console,console=true"),
        "--block".to_owned(),
        format!("path={},ro=true", img.os_img),
        "--block".to_owned(),
        format!("path={},ro=true", img.systemos_img),
        "--block".to_owned(),
        format!("path={},ro=true", img.app_img),
        "--block".to_owned(),
        format!("path={},ro=false", img.data_img),
    ];

    let mut env = Vec::new();
    if gpu == ResolvedGpu::Share {
        args.push("--gpu".to_owned());
        args.push("backend=virglrenderer,context-types=cross-domain,udmabuf=true".to_owned());
        env.push(("ONEIOS_GUNYAH_SHARE".to_owned(), "/dev/gunyah_share".to_owned()));
        env.push(("ONEIOS_UDMABUF".to_owned(), "/dev/udmabuf".to_owned()));
    }

    if let Some(dtb) = &cfg.dtb {
        args.push("--device-tree-overlay".to_owned());
        args.push(dtb.clone());
    }
    if let Some(params) = &cfg.params {
        args.push("--params".to_owned());
        args.push(params.clone());
    }

    // Kernel image positional argument last.
    args.push(img.kernel.clone());

    if let Some(seed) = &img.data_seed {
        warnings.push(format!("data.img not yet present; would seed from {seed}"));
    }

    Ok(CrosvmPlan { program, args, env, mem_mib, vcpus, gpu, socket_path, console_log, warnings })
}

fn resolve_custom_crosvm(path: Option<&str>) -> Result<Option<String>, PreflightError> {
    let Some(p) = path else {
        return Ok(None);
    };
    let meta = fs::metadata(p).map_err(|e| PreflightError::refused(format!("gunyah-crosvm {p:?} not found: {e}")))?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(PreflightError::refused(format!("gunyah-crosvm {p:?} is not an executable file")));
    }
    Ok(Some(p.to_owned()))
}

fn resolve_mem_mib(cfg: &RunnerConfig, probe: &GunyahProbe, warnings: &mut Vec<String>) -> Result<u64, PreflightError> {
    let reserve_mib = cfg.ram_session_reserve >> 20;
    let hp_budget = probe.memory.total_2m_mib.saturating_sub(reserve_mib);
    let avail_budget = if probe.memory.mem_available_mib > 0 {
        probe.memory.mem_available_mib.saturating_sub(reserve_mib)
    } else {
        hp_budget
    };
    // Gunyah maps memory in 2 MiB blocks; align budget down to a 2 MiB boundary.
    let budget = hp_budget.min(avail_budget) & !1;

    match cfg.mem_mib {
        None => {
            if budget >= MIN_MEM_MIB {
                Ok(budget.min(AUTO_MEM_MAX_MIB) & !1)
            } else if cfg.force && cfg.dry_run {
                warnings.push(format!(
                    "forced dry-run: hugepage budget ({budget} MiB after {reserve_mib} MiB reserve) below {MIN_MEM_MIB} MiB; using 2048 MiB placeholder"
                ));
                Ok(2048)
            } else {
                Err(PreflightError::refused(format!(
                    "preflight refused: available 2 MiB hugepage budget is {budget} MiB after keeping {reserve_mib} MiB ram-session-reserve (need at least {MIN_MEM_MIB} MiB); use xnuhost"
                )))
            }
        }
        Some(requested) => {
            let aligned = (requested & !1).max(MIN_MEM_MIB);
            if probe.memory.total_2m_mib > 0 && aligned > budget {
                if budget >= MIN_MEM_MIB {
                    warnings.push(format!(
                        "gunyah-mem-mib={requested} capped to {budget} MiB (total_2m={} MiB minus ram-session-reserve={reserve_mib} MiB)",
                        probe.memory.total_2m_mib
                    ));
                    Ok(budget)
                } else if cfg.force && cfg.dry_run {
                    warnings
                        .push(format!("forced dry-run: keeping gunyah-mem-mib={aligned} despite budget {budget} MiB"));
                    Ok(aligned)
                } else {
                    Err(PreflightError::refused(format!(
                        "preflight refused: gunyah-mem-mib={requested} exceeds available budget {budget} MiB after {reserve_mib} MiB ram-session-reserve; use xnuhost"
                    )))
                }
            } else {
                Ok(aligned)
            }
        }
    }
}

/// Counts online host CPUs from `<host_root>/sys/devices/system/cpu/online` (or `available_parallelism`), capped at 8.
pub fn resolve_vcpus(cfg: &RunnerConfig) -> u32 {
    if let Some(n) = cfg.vcpus {
        return n.clamp(1, MAX_VCPUS);
    }
    let online_path = if cfg.host_root.is_empty() {
        "/sys/devices/system/cpu/online".to_owned()
    } else {
        format!("{}/sys/devices/system/cpu/online", cfg.host_root.trim_end_matches('/'))
    };
    let count = xfs::read_text(&online_path)
        .and_then(|s| parse_cpu_list_count(&s))
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get() as u32));
    count.clamp(1, MAX_VCPUS)
}

/// Parses a Linux cpulist string such as `"0-7"` or `"0-3,6-7"` into its CPU count.
pub fn parse_cpu_list_count(list: &str) -> Option<u32> {
    let mut total = 0u32;
    for part in list.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let start = a.trim().parse::<u32>().ok()?;
            let end = b.trim().parse::<u32>().ok()?;
            if end < start {
                return None;
            }
            total = total.saturating_add(end - start + 1);
        } else {
            let _ = part.parse::<u32>().ok()?;
            total = total.saturating_add(1);
        }
    }
    (total > 0).then_some(total)
}

impl CrosvmPlan {
    /// Formats a clean redacted command plan suitable for logs and `--dry-run`.
    pub fn format_plan(&self) -> String {
        let mut out = String::new();
        out += &format!(
            "oneios-gunyah: plan: mem={} MiB vcpus={} gpu={} socket={} console={}\n",
            self.mem_mib,
            self.vcpus,
            self.gpu.as_str(),
            self.socket_path,
            self.console_log
        );
        for w in &self.warnings {
            out += &format!("oneios-gunyah: warning: {w}\n");
        }
        for (k, v) in &self.env {
            let shown = if is_sensitive_key(k) { "<redacted>" } else { v.as_str() };
            out += &format!("oneios-gunyah: env: {k}={shown}\n");
        }
        let mut cmd = shell_quote(&self.program);
        for arg in &self.args {
            cmd.push(' ');
            cmd.push_str(&shell_quote(arg));
        }
        out += &format!("oneios-gunyah: cmd: {cmd}\n");
        out
    }
}

fn is_sensitive_key(k: &str) -> bool {
    let up = k.to_ascii_uppercase();
    up.contains("SECRET") || up.contains("TOKEN") || up.contains("PASSWORD") || up.contains("KEY")
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./=,:+@".contains(&b)) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}
