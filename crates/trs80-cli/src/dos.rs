//! `trs80 dos` — which operating systems exist, and where this machine keeps them.
//!
//! The images themselves are not shipped with this emulator. What is shipped is knowing
//! that they exist, what each one needs from the machine, and where each is archived, so
//! that `--dos ldos` either works or says exactly what to do next.
//!
//! The search path is the one `--dos` uses: `--disk-dir`, else the `disk_dir` a settings file
//! saves (`./trs80.toml`, or the file `--config` names), then `$TRS80_DISK_DIR`, then
//! `./disks`.

use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use trs80_core::Dos;
use trs80_host::{files, DosError, DosLibrary};

#[derive(Args)]
pub struct DosArgs {
    #[command(subcommand)]
    pub op: DosOp,
    /// Look here first, before $TRS80_DISK_DIR and ./disks. In place of the folder a
    /// settings file saves.
    #[arg(long, value_name = "DIR", global = true)]
    pub disk_dir: Option<PathBuf>,
    /// Read the saved folder from this file instead of looking for ./trs80.toml.
    #[arg(long = "config", value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,
    /// Ignore any saved settings, including ./trs80.toml.
    #[arg(long, global = true)]
    pub no_config: bool,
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

/// Where one system's image actually comes from.
///
/// Kept here rather than in the catalogue because it is download detail, and
/// `trs80-core` has no business holding a URL it cannot fetch. What the image should
/// look like when it arrives, its size and digest, *is* in the catalogue
/// ([`Dos::size`], [`Dos::sha256`]), because that is what the system is, however it
/// came.
struct Fetchable {
    url: &'static str,
    /// The member to pull out, when the download is an archive.
    member: Option<&'static str>,
}

fn fetchable(dos: Dos) -> Fetchable {
    match dos {
        Dos::Ldos => Fetchable {
            url: "https://www.tim-mann.org/trs80/ld1-531.zip",
            member: Some("ld1-531.dsk"),
        },
        Dos::Trsdos23 => Fetchable {
            url: "https://www.classic-computers.org.nz/system-80/disks/XENOS_trsdos-drive0.DSK",
            member: None,
        },
        Dos::Newdos80 => Fetchable {
            url: "https://www.classic-computers.org.nz/system-80/disks/NEWDOS_80sssd_jv1.DSK",
            member: None,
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

/// The search path, and the settings file its first folder came from, when it came from one.
/// The flag wins over the saved folder, as it does for `--dos`.
fn library(args: &DosArgs) -> Result<(DosLibrary, Option<PathBuf>)> {
    let saved = crate::saved_settings(args.config.as_deref(), args.no_config)?
        .and_then(|(file, s)| Some((s.folders.disk_dir?, file)))
        .filter(|_| args.disk_dir.is_none());
    let first = args
        .disk_dir
        .clone()
        .or_else(|| saved.as_ref().map(|(d, _)| d.clone()));
    let lib = DosLibrary::from_env().with_dir_opt(first);
    Ok((lib, saved.map(|(_, file)| file)))
}

pub fn dos(args: DosArgs) -> Result<()> {
    let (lib, saved_in) = library(&args)?;
    match args.op {
        DosOp::List => list(&lib),
        DosOp::Where => where_(&lib, saved_in.as_deref()),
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

fn where_(lib: &DosLibrary, saved_in: Option<&Path>) -> Result<()> {
    println!("Searched in order:");
    for (i, dir) in lib.dirs().iter().enumerate() {
        let exists = dir.is_dir();
        let from = match (i, saved_in) {
            (0, Some(file)) => format!("  (saved in {})", file.display()),
            _ => String::new(),
        };
        println!(
            "  {}{from}{}",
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
    println!(
        "\n--disk-dir comes first, else the disk_dir a settings file saves; then ${}, then \
         ./disks.",
        trs80_host::dos::DISK_DIR_VAR
    );
    Ok(())
}

fn add(lib: &DosLibrary, a: AddArgs) -> Result<()> {
    let dos = Dos::parse(&a.name).ok_or_else(|| DosError::unknown(&a.name))?;
    // Read it first: an image that does not parse is not one `--dos` could have booted,
    // and finding that out now beats finding it out at a blank screen.
    // The bytes are copied as they are, so they are read here rather than decoded and
    // re-encoded; the size limit and the wording are `DiskHost::read`'s.
    let bytes = files::read_at_most(&a.image, files::DISK_MOST)
        .with_context(|| format!("reading {}", a.image.display()))?;
    let (format, image) = trs80_disk::detect::parse(&bytes)
        .map_err(|e| anyhow::anyhow!("{}: {e}", a.image.display()))?;

    let target = lib.destination(dos);
    crate::disk::write_image(&target, &bytes, a.force, "replace")?;

    println!(
        "{} is now {} ({}, {} tracks)",
        dos.title(),
        target.display(),
        format.name(),
        image.tracks()
    );
    // Copied either way: another release may be just what someone wants. But `--dos` boots
    // it with what is known about the catalogued one, so say when it is not that one.
    let got = trs80_core::sha256::hex(&bytes);
    if bytes.len() == dos.size() && got == dos.sha256() {
        println!("It matches the catalogue: sha256 {got}");
    } else {
        eprintln!(
            "trs80: this is not the catalogued image of {}, and --dos {} boots it with what is \
             known about that one\n  expected {} bytes, sha256 {}\n  got      {} bytes, \
             sha256 {got}",
            dos.title(),
            dos.name(),
            dos.size(),
            dos.sha256(),
            bytes.len()
        );
    }
    Ok(())
}

/// Download one system's image.
///
/// The transfer shells out to whatever the machine already has, through
/// `trs80_host::fetch`. This project hand-wrote its HTTP *server* rather than take a
/// dependency, and `--no-default-features` exists so a headless build links nothing outside
/// libc; adding a TLS stack to fetch one 90 KB file would undo both.
///
/// With no downloader present it is not a failure so much as a redirection: the URL, the
/// digest and the `dos add` command are printed, which is the whole job done by hand.
fn fetch(lib: &DosLibrary, a: FetchArgs) -> Result<()> {
    let dos = Dos::parse(&a.name).ok_or_else(|| DosError::unknown(&a.name))?;
    let spec = fetchable(dos);
    let target = lib.destination(dos);
    // Asked before the download as well as at the write, so nothing is fetched for nothing.
    if !files::may_write(&target, a.force) {
        bail!("{}", files::already_there(&target, "--force", "replace"));
    }

    let Some(tool) = trs80_host::fetch::downloader() else {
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
            dos.size(),
            dos.sha256()
        );
        bail!("{}", trs80_host::fetch::none_found());
    };

    crate::say(&format!("fetching {} from {}", dos.title(), spec.url));
    let downloaded = tool.get(spec.url, trs80_host::fetch::Progress::Bar)?;

    // The archive's own comment is where one of these carries its licence notice, and
    // that notice asks to travel with the software. Printing it is reporting what the
    // file says, which is the only claim this project makes about any of these. Kept until
    // the image is known to be the right one: nothing from a file off the internet is
    // printed before it has been checked.
    let notice = spec
        .member
        .and_then(|_| crate::zip::comment(&downloaded))
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());

    let image = match spec.member {
        Some(m) => crate::zip::extract(&downloaded, m, dos.size()).with_context(|| {
            format!(
                "{} did not send the archive expected; the site may have changed",
                spec.url
            )
        })?,
        None => downloaded,
    };

    // Length first: free, and it catches the common failure — a transfer that stopped
    // early, or an archive page served in place of the file.
    if image.len() != dos.size() {
        bail!(
            "{} is {} bytes and should be {}; the download did not finish, or what is at \
             that URL has changed",
            dos.filename(),
            image.len(),
            dos.size()
        );
    }
    let got = trs80_core::sha256::hex(&image);
    if got != dos.sha256() {
        bail!(
            "{} does not match the catalogue.\n  expected {}\n  got      {}\nWhat is at \
             {} is not what this build was written against.",
            dos.filename(),
            dos.sha256(),
            got,
            spec.url
        );
    }

    if let Some(text) = notice {
        println!("\n--- notice carried in the archive ---\n{text}\n---");
    }
    crate::disk::write_image(&target, &image, a.force, "replace")?;
    println!("{} is now {}", dos.title(), target.display());
    println!("Run: trs80 run --dos {}", dos.name());
    Ok(())
}
