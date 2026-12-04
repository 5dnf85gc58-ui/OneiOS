use async_channel::{Receiver, unbounded};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

/// A command ready to be executed or displayed in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub display_label: String,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>, args: Vec<String>, display_label: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args,
            cwd: None,
            env: Vec::new(),
            display_label: display_label.into(),
        }
    }

    pub fn with_cwd(mut self, cwd: PathBuf) -> Self {
        self.cwd = Some(cwd);
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, val: impl Into<String>) -> Self {
        self.env.push((key.into(), val.into()));
        self
    }

    /// Render a clean shell-like preview string for showing in the UI.
    pub fn preview_command(&self) -> String {
        let mut parts = Vec::new();
        for (k, v) in &self.env {
            parts.push(format!("{k}={v}"));
        }
        parts.push(self.program.clone());
        for a in &self.args {
            if a.contains(' ') || a.contains('\t') {
                parts.push(format!("\"{a}\""));
            } else {
                parts.push(a.clone());
            }
        }
        parts.join(" ")
    }

    pub fn to_std_command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        if let Some(cwd) = &self.cwd {
            cmd.current_dir(cwd);
        }
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        cmd
    }
}

/// Incremental event emitted by a streaming subprocess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Line { is_stderr: bool, text: String },
    Exited { code: Option<i32>, cancelled: bool },
    Error(String),
}

/// Optional fields let a compiler phase report activity before it knows the amount of work.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct BuildProgress {
    phase: Option<String>,
    done: Option<f64>,
    total: Option<f64>,
    unit: Option<String>,
    rate: Option<f64>,
    eta_secs: Option<f64>,
    elapsed_secs: Option<f64>,
}

impl BuildProgress {
    pub fn phase(&self) -> Option<&str> {
        self.phase.as_deref()
    }

    pub fn parse(line: &str) -> Option<Self> {
        serde_json::from_str(line.strip_prefix("@@BUILD_PROGRESS ")?).ok()
    }

    pub fn label(&self) -> String {
        let mut fields = Vec::new();
        if let Some(phase) = self.phase.as_deref().filter(|s| !s.is_empty()) {
            fields.push(phase.replace('-', " "));
        }
        let unit = self.unit.as_deref().unwrap_or("");
        let bytes = matches!(unit, "B" | "byte" | "bytes");
        if let Some(done) = self.done.filter(|d| *d >= 0.0) {
            if let Some(total) = self.total.filter(|t| *t > 0.0) {
                let percent = (100.0 * done / total).clamp(0.0, 100.0);
                if bytes {
                    fields.push(format!("{} / {} ({percent:.0}%)", byte_size(done), byte_size(total)));
                } else {
                    let suffix = if unit.is_empty() { String::new() } else { format!(" {unit}") };
                    fields.push(format!("{done:.0} / {total:.0}{suffix} ({percent:.0}%)"));
                }
            } else if done > 0.0 {
                if bytes {
                    fields.push(byte_size(done));
                } else if !unit.is_empty() {
                    fields.push(format!("{done:.0} {unit}"));
                }
            }
        }
        if let Some(rate) = self.rate.filter(|r| *r > 0.0) {
            if bytes {
                fields.push(format!("{}/s", byte_size(rate)));
            } else if !unit.is_empty() {
                fields.push(format!("{rate:.1} {unit}/s"));
            }
        }
        if let Some(eta) = self.eta_secs.filter(|t| *t >= 0.0) {
            fields.push(format!("ETA {}", duration(eta)));
        } else if let Some(elapsed) = self.elapsed_secs.filter(|t| *t > 0.0) {
            fields.push(format!("{} elapsed", duration(elapsed)));
        }
        fields.join(" · ")
    }
}

fn byte_size(bytes: f64) -> String {
    for (size, unit) in [(1_073_741_824.0, "GiB"), (1_048_576.0, "MiB"), (1_024.0, "KiB")] {
        if bytes >= size {
            return format!("{:.1} {unit}", bytes / size);
        }
    }
    format!("{bytes:.0} B")
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

/// Handle to cancel a running background process.
#[derive(Clone)]
pub struct CancelHandle {
    pid: u32,
    cancelled: Arc<AtomicBool>,
}

impl CancelHandle {
    /// True when both handles control the same spawned process.
    pub fn same_as(&self, other: &CancelHandle) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Request process termination without blocking the UI thread.
    pub fn cancel(&self) {
        if self.cancelled.swap(true, Ordering::SeqCst) {
            return;
        }
        let pid = self.pid;
        thread::spawn(move || {
            #[cfg(unix)]
            {
                // Send SIGTERM first so scripts/tools can clean up gracefully.
                let _ = Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status();
            }
            #[cfg(windows)]
            {
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .status();
            }
        });
    }
}

/// Spawn a subprocess and stream stdout/stderr lines asynchronously over an `async_channel`.
/// Uses blocking pipe reads on dedicated OS threads (no sleep, no polling loops).
pub fn spawn_streaming(spec: CommandSpec) -> Result<(CancelHandle, Receiver<StreamEvent>), String> {
    let mut cmd = spec.to_std_command();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start `{}`: {e}", spec.program))?;

    let pid = child.id();
    let cancelled = Arc::new(AtomicBool::new(false));
    let handle = CancelHandle {
        pid,
        cancelled: Arc::clone(&cancelled),
    };

    let (tx, rx) = unbounded();

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let tx_out = tx.clone();
    let out_thread = thread::spawn(move || {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = String::new();
            loop {
                buf.clear();
                match reader.read_line(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = buf.trim_end_matches(['\r', '\n']).to_string();
                        if tx_out
                            .send_blocking(StreamEvent::Line {
                                is_stderr: false,
                                text: line,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx_out.send_blocking(StreamEvent::Error(format!(
                            "stdout read error: {e}"
                        )));
                        break;
                    }
                }
            }
        }
    });

    let tx_err = tx.clone();
    let err_thread = thread::spawn(move || {
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = String::new();
            loop {
                buf.clear();
                match reader.read_line(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = buf.trim_end_matches(['\r', '\n']).to_string();
                        if tx_err
                            .send_blocking(StreamEvent::Line {
                                is_stderr: true,
                                text: line,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx_err.send_blocking(StreamEvent::Error(format!(
                            "stderr read error: {e}"
                        )));
                        break;
                    }
                }
            }
        }
    });

    thread::spawn(move || {
        let _ = out_thread.join();
        let _ = err_thread.join();
        match child.wait() {
            Ok(status) => {
                let _ = tx.send_blocking(StreamEvent::Exited {
                    code: status.code(),
                    cancelled: cancelled.load(Ordering::SeqCst),
                });
            }
            Err(e) => {
                let _ = tx.send_blocking(StreamEvent::Error(format!("wait error: {e}")));
            }
        }
    });

    Ok((handle, rx))
}

/// Run a short command to completion and capture its combined output.
pub fn run_capture(spec: &CommandSpec) -> Result<(Option<i32>, String, String), String> {
    let out = spec
        .to_std_command()
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run `{}`: {e}", spec.program))?;
    Ok((
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_stdout_and_stderr_lines_to_completion() {
        let spec = CommandSpec::new(
            "sh",
            vec![
                "-c".to_string(),
                "echo hello-out; echo hello-err >&2; exit 0".to_string(),
            ],
            "test echo",
        );
        let (_handle, rx) = spawn_streaming(spec).unwrap();
        let mut saw_out = false;
        let mut saw_err = false;
        let mut exit_code = None;

        while let Ok(ev) = rx.recv_blocking() {
            match ev {
                StreamEvent::Line {
                    is_stderr: false,
                    text,
                } if text == "hello-out" => saw_out = true,
                StreamEvent::Line {
                    is_stderr: true,
                    text,
                } if text == "hello-err" => saw_err = true,
                StreamEvent::Exited { code, cancelled } => {
                    assert!(!cancelled);
                    exit_code = code;
                }
                _ => {}
            }
        }

        assert!(saw_out);
        assert!(saw_err);
        assert_eq!(exit_code, Some(0));
    }

    #[test]
    fn preview_command_formats_env_and_quotes() {
        let spec = CommandSpec::new(
            "sh",
            vec!["script.sh".into(), "path with space".into()],
            "demo",
        )
        .with_env("HOSTED_OUT", "gui-test");
        assert_eq!(
            spec.preview_command(),
            "HOSTED_OUT=gui-test sh script.sh \"path with space\""
        );
    }

    #[test]
    fn build_progress_formats_speed_eta_and_elapsed_time() {
        let progress = BuildProgress::parse(
            r#"@@BUILD_PROGRESS {"phase":"download","done":536870912,"total":1073741824,"unit":"bytes","rate":33554432,"eta_secs":16,"elapsed_secs":12}"#,
        )
        .unwrap();
        assert_eq!(
            progress.label(),
            "download · 512.0 MiB / 1.0 GiB (50%) · 32.0 MiB/s · ETA 16s"
        );
        let compiling = BuildProgress::parse(
            r#"@@BUILD_PROGRESS {"phase":"camera compile","done":null,"total":null,"unit":null,"rate":null,"eta_secs":null,"elapsed_secs":3}"#,
        )
        .unwrap();
        assert_eq!(compiling.label(), "camera compile · 3s elapsed");
        assert!(BuildProgress::parse("ordinary compiler output").is_none());
    }
}
