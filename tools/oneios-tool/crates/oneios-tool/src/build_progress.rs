use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Instant;

use clap::ValueEnum;
use oneios_common::job::{self, Reading, Sink, Snapshot};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Mode {
    Text,
    Json,
    Bars,
    Off,
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// The display selected by the top-level build command. Child build lanes use
/// this to decide whether their progress records need to remain JSON.
pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Json,
        2 => Mode::Off,
        3 => Mode::Bars,
        _ => Mode::Text,
    }
}

pub fn install(mode: Mode) {
    MODE.store(
        match mode {
            Mode::Text => 0,
            Mode::Json => 1,
            Mode::Off => 2,
            Mode::Bars => 3,
        },
        Ordering::Relaxed,
    );
    if !matches!(mode, Mode::Off) {
        let args: Vec<String> = std::env::args().collect();
        let lane = if args.get(2).map(String::as_str) == Some("--progress") {
            args.get(4).cloned()
        } else {
            args.get(2).cloned()
        }
        .unwrap_or_else(|| "build".to_owned());
        job::set_sink(Some(Arc::new(Reporter {
            mode,
            started: Instant::now(),
            lane,
        })));
    }
}

struct Reporter {
    mode: Mode,
    started: Instant,
    lane: String,
}

impl Reporter {
    fn json(&self, phase: &str, progress: Option<&Snapshot>) {
        eprintln!(
            "@@BUILD_PROGRESS {}",
            json!({
                "phase": phase,
                "done": progress.map(|p| p.done),
                "total": progress.map(|p| p.total),
                "unit": progress.map(|p| p.unit),
                "rate": progress.and_then(|p| p.rate),
                "eta_secs": progress.and_then(|p| p.eta),
                "elapsed_secs": self.started.elapsed().as_secs(),
            })
        );
    }
}

impl Sink for Reporter {
    fn step(&self, step: &str) {
        match self.mode {
            Mode::Text => eprintln!("[{:>4}s] {step}", self.started.elapsed().as_secs()),
            Mode::Json => self.json(step, None),
            Mode::Bars => crate::build_bars::shared().progress(
                &self.lane,
                &json!({
                    "phase": step,
                    "done": null,
                    "total": null,
                    "unit": null,
                    "rate": null,
                    "eta_secs": null,
                    "elapsed_secs": self.started.elapsed().as_secs(),
                }),
            ),
            Mode::Off => {}
        }
    }

    fn progress(&self, p: &Snapshot) {
        match self.mode {
            Mode::Json => self.json(&p.step, Some(p)),
            Mode::Bars => crate::build_bars::shared().progress(
                &self.lane,
                &json!({
                    "phase": p.step,
                    "done": p.done,
                    "total": p.total,
                    "unit": p.unit,
                    "rate": p.rate,
                    "eta_secs": p.eta,
                    "elapsed_secs": self.started.elapsed().as_secs(),
                }),
            ),
            Mode::Off => {}
            Mode::Text => {
                let amount = |n: u64| {
                    if p.unit == "bytes" {
                        format!("{:.1} MiB", n as f64 / 1048576.0)
                    } else {
                        format!("{n} {}", p.unit)
                    }
                };
                let total = if p.total > 0 {
                    format!(
                        " / {} ({:.0}%)",
                        amount(p.total),
                        100.0 * p.done as f64 / p.total as f64
                    )
                } else {
                    String::new()
                };
                let rate = p
                    .rate
                    .map(|rate| {
                        if p.unit == "bytes" {
                            format!("  {:.1} MiB/s", rate / 1048576.0)
                        } else {
                            format!("  {rate:.1} {}/s", p.unit)
                        }
                    })
                    .unwrap_or_default();
                let eta = p.eta.map(|eta| format!("  ETA {eta}s")).unwrap_or_default();
                eprintln!(
                    "[{:>4}s] {}  {}{total}{rate}{eta}",
                    self.started.elapsed().as_secs(),
                    p.step,
                    amount(p.done)
                );
            }
        }
    }

    fn row(&self, _: &str, _: &[(&str, Value)]) {}
    fn heat(&self, _: &str, _: &str, _: &str, _: &Reading) {}
}
