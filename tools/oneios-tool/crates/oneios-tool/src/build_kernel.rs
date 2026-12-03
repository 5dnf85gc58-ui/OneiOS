//! Build the hosted kernel and its audited collection for one iOS build.

use clap::{Args as ClapArgs, ValueEnum};
use oneios_common::{job, json};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Crypto {
    Original,
    Source,
}

#[derive(ClapArgs, Debug)]
pub struct Args {
    /// iOS build or full hosted OS profile name
    #[arg(long, default_value = "24B156")]
    pub profile: String,
    /// Build work tree name, with the iOS build appended
    #[arg(long, default_value = "cli")]
    pub out: String,
    /// Corecrypto provider for the hosted kernel
    #[arg(long, value_enum, default_value = "original")]
    pub crypto: Crypto,
    /// Build and use a RELEASE reference (or use reference.macho beside --kernel)
    #[arg(long)]
    pub reference: bool,
    /// Compile xnu.macho only
    #[arg(long, conflicts_with = "kernel")]
    pub no_prelink: bool,
    /// Prelink an existing hosted xnu.macho instead of compiling one
    #[arg(long, value_name = "FILE")]
    pub kernel: Option<PathBuf>,
}

fn profile(name: &str) -> Result<(&'static str, &'static str, &'static str), String> {
    match name {
        "24A446" | "ios-27.0.1-24A446" => {
            Ok(("24A446", "ios-27.0.1-24A446", "ios-27.0.1-iPhone18,2.toml"))
        }
        "24B156" | "ios-27.2.1-24B156" => {
            Ok(("24B156", "ios-27.2.1-24B156", "ios-27.2.1-iPhone18,2.toml"))
        }
        _ => Err(format!(
            "unsupported hosted profile {name:?}; choose 24A446 or 24B156"
        )),
    }
}

fn text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("path is not UTF-8: {}", path.display()))
}

fn prepare_inputs(root: &Path, build: &str, profile: &str) -> Result<PathBuf, String> {
    let out = root.join("out/kernel-inputs").join(build);
    let cache = out.join("kernelcache.macho");
    let tree = out.join("devicetree.bin");
    if cache.is_file() && tree.is_file() {
        println!("build kernel: using decoded inputs in {}", out.display());
        return Ok(cache);
    }

    let members = oneios_image::profile_text(profile, "members").map_err(|e| e.to_string())?;
    let member = |role| {
        members
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let name = fields.next()?;
                let local = fields.nth(1)?;
                (name == role).then_some(local)
            })
            .next()
            .ok_or_else(|| format!("{profile}: no {role} member"))
    };
    let cache_member = member("kernelcache")?;
    let tree_member = member("devicetree")?;
    let have_members =
        |dir: &Path| dir.join(cache_member).is_file() && dir.join(tree_member).is_file();
    let user_inputs = std::env::var_os("INPUTS").map(PathBuf::from);
    let full = user_inputs
        .as_ref()
        .map(|dir| root.join(dir))
        .unwrap_or_else(|| root.join("inputs").join(build));
    let inputs = if have_members(&full) || user_inputs.is_some() {
        full
    } else {
        out.join("ipsw")
    };
    if !have_members(&inputs) {
        println!("build kernel: fetching the {build} kernel and device tree inputs");
        oneios_image::fetch(
            profile,
            text(&inputs)?,
            4,
            Some("kernelcache,devicetree,buildmanifest"),
            None,
            true,
        )
        .map_err(|e| e.to_string())?;
    }

    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (input, output) in [(cache_member, &cache), (tree_member, &tree)] {
        let mut tmp = output.as_os_str().to_os_string();
        tmp.push(".partial");
        let tmp = job::temp(PathBuf::from(tmp));
        println!(
            "{}",
            oneios_image::im4p::cmd(text(&inputs.join(input))?, text(tmp.path())?)
                .map_err(|e| e.to_string())?
        );
        fs::rename(tmp.path(), output).map_err(|e| format!("{}: {e}", output.display()))?;
        tmp.keep();
    }
    Ok(cache)
}

pub fn run(args: Args, root: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let (build, os, ipsw) = profile(&args.profile)?;
    if args.out.is_empty()
        || !args
            .out
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    {
        return Err(
            "--out must be a name containing only ASCII letters, digits, hyphens, or underscores"
                .into(),
        );
    }
    if std::env::var_os("X18").is_some_and(|value| !value.is_empty()) && !args.no_prelink {
        return Err("X18 rewriting is only supported by kernel/prelink/build.sh".into());
    }

    let name = format!("{}-{build}", args.out);
    let output = root.join("out/kernel");
    fs::create_dir_all(&output).map_err(|e| format!("{}: {e}", output.display()))?;
    // Bootstrap stages profiles and patches in a shared pinned source checkout.
    let lock_path = output.join(".oneios-tool-build.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    lock.try_lock()
        .map_err(|e| format!("could not lock {}: {e}", lock_path.display()))?;
    let cache = if args.no_prelink {
        None
    } else {
        Some(prepare_inputs(
            &root,
            build,
            text(&root.join("profiles").join(ipsw))?,
        )?)
    };

    let kernel = if let Some(kernel) = args.kernel {
        // Explicit CLI paths are relative to the caller's working directory.
        let kernel = kernel
            .canonicalize()
            .map_err(|e| format!("{}: {e}", kernel.display()))?;
        let mut record = kernel.as_os_str().to_os_string();
        record.push(".build.json");
        let record = PathBuf::from(record);
        if record.is_file() {
            let metadata = json::load(&record).map_err(|e| format!("{}: {e}", record.display()))?;
            if metadata.get("profile").and_then(|value| value.as_str()) != Some(os) {
                return Err(format!("{} does not record profile {os}", record.display()));
            }
        }
        kernel
    } else {
        let tool =
            std::env::current_exe().map_err(|e| format!("find oneios-tool executable: {e}"))?;
        let crypto = match args.crypto {
            Crypto::Original => "original",
            Crypto::Source => "source",
        };
        println!("build kernel: compiling hosted {os} ({crypto} corecrypto)");
        let status = Command::new(root.join("kernel/build-hosted.sh"))
            .current_dir(&root)
            .env("ONEIOS_TOOL", tool)
            .env("HOSTED_OUT", &name)
            .env("ONEIOS_OS_PROFILE", os)
            .env("ONEIOS_CRYPTO", crypto)
            .env(
                "XNU_FILESET_REFERENCE",
                if args.reference { "1" } else { "0" },
            )
            .status()
            .map_err(|e| format!("start kernel/build-hosted.sh: {e}"))?;
        if !status.success() {
            return Err(format!("kernel/build-hosted.sh failed ({status})"));
        }
        output
            .join(format!("current-hosted-{name}"))
            .join("xnu.macho")
    };

    let Some(cache) = cache else { return Ok(()) };
    let repo = text(&root)?;
    let inputs = oneios_imagebuild::Prelink::from_repo(text(&kernel)?, repo, build);
    let xnuprelink = match std::env::var_os("XNUPRELINK") {
        Some(path) => text(&root.join(path))?.to_owned(),
        None => inputs.xnuprelink,
    };
    let reference = args
        .reference
        .then(|| kernel.with_file_name("reference.macho"));
    oneios_prelink::build::run(oneios_prelink::build::Args {
        kernel: inputs.xnu,
        kernelcache: text(&cache)?.to_owned(),
        profile: inputs.profile,
        reviewed: inputs.reviewed,
        more_reviewed: inputs.more_reviewed,
        pairs: inputs.pairs,
        stubs: inputs.stubs,
        xnuprelink,
        reference: reference
            .as_deref()
            .map(text)
            .transpose()?
            .map(str::to_owned),
        out: text(&output.join(format!("{build}-{}", args.out)))?.to_owned(),
        repo: Some(repo.to_owned()),
        no_git: false,
        oneios_commit: None,
        xnuprelink_commit: None,
        remove_work: false,
    })
    .map_err(|e| format!("{e:#}"))
}

pub fn main(args: Args, root: &Path) -> i32 {
    match run(args, root) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("build kernel: {error}");
            1
        }
    }
}
