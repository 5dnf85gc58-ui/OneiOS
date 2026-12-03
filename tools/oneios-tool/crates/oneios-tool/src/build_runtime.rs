// SPDX-License-Identifier: MIT

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGET: &str = "aarch64-linux-android";
const NDK_REVISION: &str = "28.2.13676358";
const STATIC: &[&str] = &[
    "xnuhost",
    "gpuctl",
    "bridgectl",
    "wifictl",
    "brightctl",
    "batteryctl",
    "thermalctl",
    "sensorctl",
];
const DYNAMIC: &[&str] = &[
    "oneios-audio",
    "oneios-camera",
    "camctl",
    "oneios-encoder",
    "encctl",
];
const USAGE: &str =
    "usage: oneios-tool build runtime [--with-gunyah] STAGE | gunyah [OUT] | --test";

fn setting(name: &str) -> Option<OsString> {
    env::var_os(name).filter(|v| !v.is_empty())
}

fn checked(command: &mut Command) -> io::Result<()> {
    let status = command.status().map_err(|err| {
        io::Error::new(
            err.kind(),
            format!(
                "could not start {}: {err}",
                command.get_program().to_string_lossy()
            ),
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{}: {status}",
            command.get_program().to_string_lossy()
        )))
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    fn new(target: &Path) -> io::Result<Self> {
        fs::create_dir_all(target)?;
        let output = Command::new("mktemp")
            .arg("-d")
            .arg(target.join("display-stage.XXXXXX"))
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "mktemp: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            )));
        }
        use std::os::unix::ffi::OsStringExt;
        let mut path = output.stdout;
        if path.last() == Some(&b'\n') {
            path.pop();
        }
        Ok(Self(PathBuf::from(OsString::from_vec(path))))
    }
}

struct Build {
    runtime: PathBuf,
    ndk: PathBuf,
    tools: PathBuf,
    path: OsString,
    virgl: Option<PathBuf>,
}

impl Build {
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.runtime)
            .env("NDK", &self.ndk)
            .env("PATH", &self.path);
        if let Some(virgl) = &self.virgl {
            command.env("VIRGL", virgl);
        }
        command
    }

    fn cargo(&self, target_dir: &Path, static_link: bool, args: &[&str]) -> io::Result<()> {
        let mut command = self.command("cargo");
        command.env("CARGO_TARGET_DIR", target_dir).args([
            "build",
            "--release",
            "--locked",
            "--target",
            TARGET,
        ]);
        if static_link {
            command.args([
                "--config",
                &format!(r#"target.{TARGET}.rustflags=["-C","target-feature=+crt-static"]"#),
            ]);
        }
        checked(command.args(args))
    }

    fn strip(&self, src: &Path, dest: &Path) -> io::Result<()> {
        checked(
            self.command(self.tools.join("llvm-strip"))
                .arg("-o")
                .arg(dest)
                .arg(src),
        )?;
        mode(dest, 0o755)
    }

    fn stage(&self, target_dir: &Path, stage: &Path, names: &[&str]) -> io::Result<()> {
        let build_dir = target_dir.join(TARGET).join("release");
        for name in names {
            self.strip(&build_dir.join(name), &stage.join("bin").join(name))?;
        }
        Ok(())
    }
}

fn mode(path: &Path, bits: u32) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(bits))
}

fn runtime(stage: &Path, only_gunyah: bool, require_gunyah: bool) -> io::Result<()> {
    let root = std::path::absolute(oneios_phone::cycle::repo_root().map_err(io::Error::other)?)?;
    let stage = std::path::absolute(stage)?;
    let runtime = root.join("runtime");
    let home = setting("HOME").map(PathBuf::from);
    let darwin = cfg!(target_os = "macos");
    let ndk = ["NDK", "ANDROID_NDK_ROOT", "ANDROID_NDK_HOME"]
        .into_iter()
        .find_map(setting)
        .map(PathBuf::from)
        .or_else(|| {
            home.as_ref().map(|h| {
                h.join(if darwin {
                    "Library/Android/sdk"
                } else {
                    "Android/Sdk"
                })
                .join("ndk")
                .join(NDK_REVISION)
            })
        })
        .ok_or_else(|| io::Error::other("set NDK to an Android NDK directory"))?;
    let ndk = std::path::absolute(ndk)?;
    let host = if darwin {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let tools = ndk.join("toolchains/llvm/prebuilt").join(host).join("bin");
    let clang = tools.join("aarch64-linux-android30-clang");
    if !clang
        .metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    {
        return Err(io::Error::other(format!(
            "no NDK compiler at {}",
            clang.display()
        )));
    }
    let cargo_bin = home.map(|h| h.join(".cargo/bin")).filter(|p| p.is_dir());
    let path = setting("PATH").unwrap_or_default();
    let path = env::join_paths(cargo_bin.into_iter().chain(env::split_paths(&path)))
        .map_err(io::Error::other)?;
    let gunyah = runtime.join("gunyah/Cargo.toml");
    if require_gunyah && !gunyah.is_file() {
        return Err(io::Error::other(format!(
            "Gunyah requested but {} is missing",
            gunyah.display()
        )));
    }
    let virgl = if only_gunyah {
        None
    } else {
        let dir = std::path::absolute(
            setting("VIRGL")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("external/virglrenderer")),
        )?;
        if !dir.join("src/drm/drm2kgsl/drm2kgsl_renderer.c").is_file()
            && setting("XNUHOST_2D_ONLY").as_deref() != Some(std::ffi::OsStr::new("1"))
        {
            return Err(io::Error::other(format!(
                "no GPU renderer under {}. Fetch it with scripts/setup/get-references.sh virglrenderer, or set XNUHOST_2D_ONLY=1 for a 2D-only stage",
                dir.display()
            )));
        }
        // Pass the resolved path even when VIRGL was unset. Cargo tracks this
        // variable and will regenerate an earlier 2D-only renderer build.
        Some(dir)
    };
    let build = Build {
        runtime,
        ndk,
        tools,
        path,
        virgl,
    };
    let target = build.runtime.join("target");
    let static_dir = target.join("android-static");
    let dynamic_dir = target.join("android");
    fs::create_dir_all(stage.join("bin"))?;

    if !only_gunyah {
        fs::create_dir_all(stage.join("lib"))?;
        build.cargo(&static_dir, true, &["-p", "xnuhost", "--bins"])?;
        build.cargo(
            &static_dir,
            true,
            &[
                "-p",
                "onebridges",
                "--bin",
                "bridgectl",
                "--bin",
                "wifictl",
                "--bin",
                "brightctl",
                "--bin",
                "batteryctl",
                "--bin",
                "thermalctl",
                "--bin",
                "sensorctl",
            ],
        )?;
        build.stage(&static_dir, &stage, STATIC)?;
    }
    if require_gunyah || gunyah.is_file() {
        build.cargo(
            &static_dir,
            true,
            &["-p", "oneios-gunyah", "--bin", "oneios-gunyah"],
        )?;
        build.stage(&static_dir, &stage, &["oneios-gunyah"])?;
    }
    if !only_gunyah {
        build.cargo(
            &dynamic_dir,
            false,
            &["-p", "onebridges", "--bin", "oneios-audio"],
        )?;
        build.cargo(&dynamic_dir, false, &["-p", "onecamera", "--bins"])?;
        build.cargo(&dynamic_dir, false, &["-p", "oneencoder", "--bins"])?;
        build.stage(&dynamic_dir, &stage, DYNAMIC)?;

        let net = stage.join("bin/oneios-net.sh");
        fs::copy(build.runtime.join("bridges/net/oneios-net.sh"), &net)?;
        mode(&net, 0o755)?;

        let display = Scratch::new(&target)?;
        checked(
            build
                .command(build.runtime.join("display/build-android.sh"))
                .env("CARGO_TARGET_DIR", &dynamic_dir)
                .arg(&display.0),
        )?;
        for name in ["oneios-display", "displayctl", "liboneios-display.so"] {
            build.strip(
                &display.0.join("bin").join(name),
                &stage.join("bin").join(name),
            )?;
        }
        let dex = stage.join("lib/oneios-display.dex");
        fs::copy(display.0.join("lib/oneios-display.dex"), &dex)?;
        mode(&dex, 0o644)?;
    }

    let output = stage.join(if only_gunyah {
        "bin/oneios-gunyah"
    } else {
        "bin/xnuhost"
    });
    let check = if only_gunyah { &output } else { &stage };
    checked(
        build
            .command(build.runtime.join("package/elf-check.sh"))
            .arg(check),
    )?;
    println!(
        "build: {} ({} bytes)",
        output.display(),
        output.metadata()?.len()
    );
    Ok(())
}

pub fn run(args: &[String]) -> i32 {
    let mut with_gunyah = setting("WITH_GUNYAH").as_deref() == Some(std::ffi::OsStr::new("1"));
    let mut literal = false;
    let mut paths = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" if !literal => {
                println!("{USAGE}");
                return 0;
            }
            "--test" if !literal => {
                let result = oneios_phone::cycle::repo_root()
                    .map_err(io::Error::other)
                    .and_then(|root| Command::new(root.join("runtime/host-tests.sh")).status());
                return match result {
                    Ok(status) => status.code().unwrap_or(1),
                    Err(err) => {
                        eprintln!("build runtime: {err}");
                        1
                    }
                };
            }
            "--with-gunyah" if !literal => with_gunyah = true,
            "--" if !literal => literal = true,
            option if !literal && option.starts_with('-') => {
                eprintln!("{USAGE}");
                return 2;
            }
            _ => paths.push(arg.as_str()),
        }
    }
    let result = match paths.as_slice() {
        ["gunyah"] => {
            let path = setting("GUNYAH_STAGE")
                .map(PathBuf::from)
                .map(Ok)
                .unwrap_or_else(|| {
                    oneios_phone::cycle::repo_root()
                        .map(|root| root.join("out/gunyah"))
                        .map_err(io::Error::other)
                });
            path.and_then(|path| runtime(&path, true, true))
        }
        ["gunyah", stage] => runtime(Path::new(stage), true, true),
        [stage] if !stage.is_empty() => runtime(Path::new(stage), false, with_gunyah),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("build runtime: {err}");
            1
        }
    }
}
