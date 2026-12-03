//! Guest build steps. Keep the pinned Metal compiler pipeline behind its existing entry point.
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Args, Parser, Subcommand, ValueEnum};
use oneios_ios::{macho::MachO, metal, sign};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const CAMERA: &str = "H9ISP.mediacapture";

#[derive(Parser)]
#[command(name = "oneios-tool build guest")]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Clone, Copy, ValueEnum)]
enum Build {
    #[value(name = "24A446")]
    A446,
    #[value(name = "24B156")]
    B156,
}

impl Build {
    fn id(self) -> &'static str {
        match self {
            Self::A446 => "24A446",
            Self::B156 => "24B156",
        }
    }

    fn target(self) -> String {
        format!("iPhone18,2 {}", self.id())
    }
}

#[derive(Args)]
struct GuestOutput {
    /// Target iPhone18,2 firmware build.
    #[arg(long, value_enum, default_value = "24B156")]
    build: Build,
    /// Directory for generated guest components.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Explicitly select the legacy 624bab3 bridge instead of metal2vulkan-rt.
    #[arg(long)]
    no_metal_rt: bool,
}

#[derive(Subcommand)]
enum Action {
    /// Build Metal, camera, and a combined GPU addon with its CDHashes.
    All(GuestOutput),
    /// Build the Metal bundle with the metal2vulkan-rt bridge.
    Metal(GuestOutput),
    /// Build the camera plugin and camera-only GPU addon.
    Camera(GuestOutput),
    /// Assemble the existing components into a combined GPU addon.
    Addon(GuestOutput),
}

pub fn run(root: &Path, args: &[String]) -> i32 {
    let cli = match Cli::try_parse_from(
        std::iter::once("guest").chain(args.iter().map(String::as_str)),
    ) {
        Ok(cli) => cli,
        Err(error) => {
            let status = error.exit_code();
            let _ = error.print();
            return status;
        }
    };
    match execute(root, cli.action) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("oneios-tool build guest: {error}");
            1
        }
    }
}

fn execute(root: &Path, action: Action) -> Result<()> {
    let settings = match &action {
        Action::All(settings)
        | Action::Metal(settings)
        | Action::Camera(settings)
        | Action::Addon(settings) => settings,
    };
    let build = settings.build;
    let (runtime, suffix) = if settings.no_metal_rt {
        ("624bab3", "-legacy")
    } else {
        ("rt", "")
    };
    let out = settings.out.clone().unwrap_or_else(|| {
        root.join("out")
            .join(format!("guest-{}{suffix}", build.id()))
    });
    fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    let camera = out.join("camera");
    let bundle = out.join("NativeAdrenoMetal.bundle");

    if matches!(action, Action::All(_) | Action::Metal(_)) {
        if settings.no_metal_rt {
            eprintln!(
                "Metal: explicitly using legacy 624bab3. Frontends requiring the rt barrier or swizzle ABI will fail to link."
            );
        }
        checked(
            Command::new(root.join("userland/metal/build.sh"))
                .current_dir(root)
                .env("ONEIOS_TOOL", std::env::current_exe()?)
                .env("METAL_RUNTIME", runtime)
                .env("ONEIOS_METAL_TARGET", build.target())
                .env("METAL_OUT", &out),
            "Metal build",
        )?;
        check_metal_target(&bundle, build, runtime)?;
    }
    if matches!(action, Action::All(_) | Action::Camera(_)) {
        build_camera(root, &camera)?;
    }
    if matches!(action, Action::All(_) | Action::Addon(_)) {
        check_metal_target(&bundle, build, runtime)?;
        metal::addon(
            &out.join("kernel.kc.gpuaddon"),
            Some(&bundle),
            Some(&camera),
            None,
        )?;
    }
    Ok(())
}

fn check_metal_target(bundle: &Path, build: Build, runtime: &str) -> Result<()> {
    let marker = bundle.join("oneios-target");
    let actual =
        fs::read_to_string(&marker).map_err(|err| format!("read {}: {err}", marker.display()))?;
    let expected = build.target();
    if actual.trim() != expected {
        return Err(format!(
            "{} targets {}, expected {expected}",
            bundle.display(),
            actual.trim()
        )
        .into());
    }
    let marker = bundle.with_extension("runtime");
    let actual =
        fs::read_to_string(&marker).map_err(|err| format!("read {}: {err}", marker.display()))?;
    if actual.trim() != runtime {
        return Err(format!(
            "{} uses Metal runtime {}, expected {runtime}",
            bundle.display(),
            actual.trim()
        )
        .into());
    }
    Ok(())
}

fn checked(command: &mut Command, step: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|error| format!("{step}: {error}"))?;
    if !status.success() {
        return Err(format!("{step}: {status}").into());
    }
    Ok(())
}

fn build_camera(root: &Path, out: &Path) -> Result<()> {
    let source = root.join("userland/camera");
    fs::create_dir_all(out)?;
    let plugin = out.join(CAMERA);
    let mut clang = Command::new(root.join("scripts/ios/ios-clang"));
    clang
        .current_dir(root)
        .args([
            "-target",
            "arm64e-apple-ios27.0",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-DONEIOS_CAMERA_IOKIT",
        ])
        .arg("-I")
        .arg(&source)
        .arg("-I")
        .arg(root.join("drivers/camera"))
        .args([
            "-dynamiclib",
            "-install_name",
            "/System/Library/MediaCapture/H9ISP.mediacapture",
        ]);
    for file in [
        "OneiOSCamera.c",
        "OneiOSCaptureDevice.c",
        "oneios_camera_formats.c",
        "oneios_camera_pool.c",
        "oneios_camera_scale.c",
        "oneios_camera_reader.c",
    ] {
        clang.arg(source.join(file));
    }
    for framework in [
        "CoreFoundation",
        "CoreMedia",
        "CoreVideo",
        "IOSurface",
        "IOKit",
    ] {
        clang.args(["-framework", framework]);
    }
    checked(clang.arg("-o").arg(&plugin), "camera compiler")?;

    let data = fs::read(&plugin)?;
    let macho = MachO::parse(&data)?;
    if macho.arch() != "arm64e" {
        return Err("camera compiler did not produce an arm64e plugin".into());
    }
    if !macho.symbols()?.iter().any(|symbol| {
        symbol.name == "_H9ISPCaptureDeviceCreate" && symbol.is_external() && !symbol.is_undefined()
    }) {
        return Err("camera plugin lacks its exported H9ISPCaptureDeviceCreate entry point".into());
    }

    let allocator = sign::allocator(root).or_else(|error| {
        if let Some(ld) = std::env::var_os("IOS_LD").filter(|value| !value.is_empty()) {
            let allocator = PathBuf::from(ld).with_file_name("codesign_allocate");
            if oneios_ios::is_executable(&allocator) {
                return Ok(allocator);
            }
        }
        if cfg!(target_os = "macos") {
            let result = Command::new("xcrun")
                .args(["--sdk", "iphoneos", "--find", "codesign_allocate"])
                .output()?;
            if result.status.success() {
                return Ok(PathBuf::from(
                    String::from_utf8_lossy(&result.stdout).trim(),
                ));
            }
        }
        Err(error)
    })?;
    let path = plugin
        .to_str()
        .ok_or("camera output path is not valid UTF-8")?;
    let signed = sign::sign(path, "com.oneios.H9ISP", None, &allocator)?;
    fs::write(out.join("cdhashes.txt"), format!("{}\n", signed.line()))?;
    metal::addon(&out.join("H9ISP.gpuaddon"), None, Some(out), None)?;
    Ok(())
}
