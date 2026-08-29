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
