//! `trs80 dos` — which operating systems exist, and where this machine keeps them.
//!
//! The images themselves are not shipped with this emulator. What is shipped is knowing
//! that they exist, what each one needs from the machine, and where each is archived, so
//! that `--dos ldos` either works or says exactly what to do next.

use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use std::path::PathBuf;
use trs80_core::Dos;
use trs80_host::DosLibrary;

#[derive(Args)]
pub struct DosArgs {
    #[command(subcommand)]
    pub op: DosOp,
    /// Look here first, before $TRS80_DISK_DIR and ./disks.
    #[arg(long, value_name = "DIR", global = true)]
    pub disk_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum DosOp {
    /// The operating systems this build knows, and which are here.
    List,
    /// The directories searched for images, and what was found in each.
    Where,
    /// Copy an image you already have into the disks directory, under its catalogue name.
    Add(AddArgs),
    /// Download an image into the disks directory.
    Fetch(FetchArgs),
}

#[derive(Args)]
pub struct FetchArgs {
    /// Which system to get: see `trs80 dos list`.
    pub name: String,
    /// Replace an image that is already there.
    #[arg(long)]
    pub force: bool,
}

/// Where one system's image actually comes from, and what it should look like when it
/// arrives.
///
/// Kept here rather than in the catalogue because it is download detail, and
/// `trs80-core` has no business holding a URL it cannot fetch. Written from an observed
/// download rather than from the archive's own claims: every length and digest below was
/// taken off the file.
struct Fetchable {
    url: &'static str,
    /// The member to pull out, when the download is an archive.
    member: Option<&'static str>,
    /// What the extracted image should weigh. Checked first, because it is free and
    /// catches a truncated transfer before a digest has to run.
    len: usize,
    sha256: &'static str,
}

fn fetchable(dos: Dos) -> Fetchable {
    match dos {
        Dos::Ldos => Fetchable {
            url: "https://www.tim-mann.org/trs80/ld1-531.zip",
            member: Some("ld1-531.dsk"),
            len: 89_600,
            sha256: "1a5ba5407140f1289ff873117ecfcf4ca6266e2ae2668662e6fb92d048b4b788",
        },
        Dos::Trsdos23 => Fetchable {
            url: "https://www.classic-computers.org.nz/system-80/disks/XENOS_trsdos-drive0.DSK",
            member: None,
            len: 89_600,
            sha256: "e6253cb3a9bb47f59493817de1719907e8b91b03de6c9f468e6e4d8174c06f3f",
        },
        Dos::Newdos80 => Fetchable {
            url: "https://www.classic-computers.org.nz/system-80/disks/NEWDOS_80sssd_jv1.DSK",
            member: None,
            len: 204_800,
            sha256: "8635baef3ad113ff67282bd1f692bde3c033d9e4510eac8579274e44ae53560f",
        },
    }
}

#[derive(Args)]
pub struct AddArgs {
    /// Which system this image is: see `trs80 dos list`.
    pub name: String,
    /// The image to copy in.
    pub image: PathBuf,
    /// Replace an image that is already there.
    #[arg(long)]
    pub force: bool,
}

fn library(disk_dir: &Option<PathBuf>) -> DosLibrary {
    let lib = DosLibrary::from_env();
    match disk_dir {
        Some(d) => lib.with_dir(d.clone()),
        None => lib,
    }
}

pub fn dos(args: DosArgs) -> Result<()> {
    let lib = library(&args.disk_dir);
    match args.op {
        DosOp::List => list(&lib),
        DosOp::Where => where_(&lib),
        DosOp::Add(a) => add(&lib, a),
        DosOp::Fetch(a) => fetch(&lib, a),
    }
}

fn list(lib: &DosLibrary) -> Result<()> {
    println!("Operating systems (--dos):");
    for dos in Dos::ALL {
        // Whether it is here is the first thing anyone wants to know, so it goes where
        // the eye lands rather than at the end of the line.
        let found = lib.find(dos);
        println!(
            "  {:<10} {:<8} {}",
            dos.name(),
            if found.is_some() { "here" } else { "missing" },
            dos.title(),
        );
        println!("             {}", dos.describe());
        match found {
            Some(path) => println!("             {}", path.display()),
            None => println!("             {}  ({})", dos.source(), dos.filename()),
        }
    }
    println!(
        "\nImages are not shipped with this emulator. `trs80 dos fetch <name>` downloads \
         one,\nand `trs80 dos add <name> <file>` takes one you already have."
    );
    Ok(())
}

fn where_(lib: &DosLibrary) -> Result<()> {
    println!("Searched in order:");
    for dir in lib.dirs() {
        let exists = dir.is_dir();
        println!(
            "  {}{}",
            dir.display(),
            if exists { "" } else { "  (not there)" }
        );
        if !exists {
            continue;
        }
        for dos in Dos::ALL {
            let candidate = dir.join(dos.filename());
            if candidate.is_file() {
                println!("      {}  {}", dos.name(), dos.filename());
            }
        }
    }
    println!("\nSet {} to change this.", trs80_host::dos::DISK_DIR_VAR);
    Ok(())
}

fn add(lib: &DosLibrary, a: AddArgs) -> Result<()> {
    let Some(dos) = Dos::parse(&a.name) else {
        let known: Vec<&str> = Dos::ALL.iter().map(|d| d.name()).collect();
        bail!(
            "unknown operating system {:?}; this build knows {}",
            a.name,
            known.join(", ")
        );
    };
    // Read it first: an image that does not parse is not one `--dos` could have booted,
    // and finding that out now beats finding it out at a blank screen.
    let bytes =
        std::fs::read(&a.image).with_context(|| format!("reading {}", a.image.display()))?;
    let (format, image) = trs80_disk::detect::parse(&bytes)
        .map_err(|e| anyhow::anyhow!("{}: {e}", a.image.display()))?;

    let target = lib.destination(dos);
    if !a.force && target.exists() {
        bail!(
            "{} already exists; pass --force to replace it",
            target.display()
        );
    }
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::copy(&a.image, &target).with_context(|| format!("copying to {}", target.display()))?;

    println!(
        "{} is now {} ({}, {} tracks)",
        dos.title(),
        target.display(),
        format.name(),
        image.tracks()
    );
    Ok(())
}

/// Download one system's image.
///
/// The transfer shells out to whatever the machine already has. This project hand-wrote
/// its HTTP *server* rather than take a dependency, and `--no-default-features` exists so
/// a headless build links nothing outside libc; adding a TLS stack to fetch one 90 KB
/// file would undo both. `scripts/install-binary.sh` already probes curl then wget for
/// exactly this reason, and this follows it.
///
/// With no downloader present it is not a failure so much as a redirection: the URL, the
/// digest and the `dos add` command are printed, which is the whole job done by hand.
fn fetch(lib: &DosLibrary, a: FetchArgs) -> Result<()> {
    let Some(dos) = Dos::parse(&a.name) else {
        let known: Vec<&str> = Dos::ALL.iter().map(|d| d.name()).collect();
        bail!(
            "unknown operating system {:?}; this build knows {}",
            a.name,
            known.join(", ")
        );
    };
    let spec = fetchable(dos);
    let target = lib.destination(dos);
    if !a.force && target.exists() {
        bail!(
            "{} already exists; pass --force to replace it",
            target.display()
        );
    }

    let Some(tool) = downloader() else {
        println!("No downloader found. To do this by hand:");
        println!("  1. Download {}", spec.url);
        if let Some(m) = spec.member {
            println!("  2. Take {m} out of it");
        }
        println!(
            "  {}. Run: trs80 dos add {} <file>",
            if spec.member.is_some() { 3 } else { 2 },
            dos.name()
        );
        println!(
            "\nThe image should be {} bytes, sha256 {}",
            spec.len, spec.sha256
        );
        bail!("no curl, wget or PowerShell on PATH");
    };

    eprintln!("Fetching {} from {}", dos.title(), spec.url);
    let downloaded = tool.get(spec.url)?;

    // The archive's own comment is where one of these carries its licence notice, and
    // that notice asks to travel with the software. Printing it is reporting what the
    // file says, which is the only claim this project makes about any of these.
    if spec.member.is_some() {
        if let Some(text) = crate::zip::comment(&downloaded) {
            let text = text.trim();
            if !text.is_empty() {
                println!("\n--- notice carried in the archive ---\n{text}\n---");
            }
        }
    }

    let image = match spec.member {
        Some(m) => crate::zip::extract(&downloaded, m)?,
        None => downloaded,
    };

    // Length first: free, and it catches the common failure — a transfer that stopped
    // early, or an archive page served in place of the file.
    if image.len() != spec.len {
        bail!(
            "{} is {} bytes and should be {}; the download did not finish, or what is at \
             that URL has changed",
            dos.filename(),
            image.len(),
            spec.len
        );
    }
    let got = crate::sha256::hex(&image);
    if got != spec.sha256 {
        bail!(
            "{} does not match the catalogue.\n  expected {}\n  got      {}\nWhat is at \
             {} is not what this build was written against.",
            dos.filename(),
            spec.sha256,
            got,
            spec.url
        );
    }

    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&target, &image).with_context(|| format!("writing {}", target.display()))?;
    println!("{} is now {}", dos.title(), target.display());
    println!("Run: trs80 run --dos {}", dos.name());
    Ok(())
}

/// A downloader this machine already has.
enum Downloader {
    Curl,
    Wget,
    PowerShell,
}

fn downloader() -> Option<Downloader> {
    let has = |cmd: &str, probe: &[&str]| {
        std::process::Command::new(cmd)
            .args(probe)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if has("curl", &["--version"]) {
        Some(Downloader::Curl)
    } else if has("wget", &["--version"]) {
        Some(Downloader::Wget)
    } else if cfg!(windows) && has("powershell", &["-Command", "$PSVersionTable"]) {
        Some(Downloader::PowerShell)
    } else {
        None
    }
}

impl Downloader {
    fn get(&self, url: &str) -> Result<Vec<u8>> {
        // To a temporary file rather than stdout: PowerShell has no clean binary stdout,
        // and a partial download is easier to spot as a short file than as a short pipe.
        let mut tmp = std::env::temp_dir();
        tmp.push(format!("trs80-fetch-{}.bin", std::process::id()));
        let out = tmp.to_string_lossy().into_owned();

        let status = match self {
            Downloader::Curl => std::process::Command::new("curl")
                .args(["-fSL", "--progress-bar", url, "-o", &out])
                .status(),
            Downloader::Wget => std::process::Command::new("wget")
                .args(["-q", "--show-progress", "-O", &out, url])
                .status(),
            Downloader::PowerShell => std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!("Invoke-WebRequest -Uri '{url}' -OutFile '{out}'"),
                ])
                .status(),
        }
        .with_context(|| format!("running the downloader for {url}"))?;

        if !status.success() {
            let _ = std::fs::remove_file(&tmp);
            bail!("could not download {url}");
        }
        let bytes = std::fs::read(&tmp).with_context(|| format!("reading {out}"))?;
        let _ = std::fs::remove_file(&tmp);
        Ok(bytes)
    }
}
