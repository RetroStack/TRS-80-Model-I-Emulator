//! `trs80 disk` — look at a disk image, convert one, or make a blank.

use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use trs80_disk::{Density, DiskImage, Format, Layout};
use trs80_host::files;

#[derive(Args)]
pub struct DiskArgs {
    #[command(subcommand)]
    pub op: DiskOp,
}

#[derive(Subcommand)]
pub enum DiskOp {
    /// Say what is on a disk: its container, geometry, sectors and any bad CRCs.
    Info(InfoArgs),
    /// Rewrite a disk in another container. The target may refuse, and says why.
    Convert(ConvertArgs),
    /// Format a blank disk.
    New(NewArgs),
}

#[derive(Args)]
pub struct InfoArgs {
    /// The disk image to inspect.
    pub input: PathBuf,
    /// List every sector rather than summarising by track.
    #[arg(long)]
    pub sectors: bool,
}

#[derive(Args)]
pub struct ConvertArgs {
    /// The disk image to read. Its container is read from its contents, not its name.
    pub input: PathBuf,
    /// Container chosen by extension: `.jv1`, `.jv3` or `.dmk`.
    pub output: PathBuf,
    /// Overwrite the output if it is already there.
    #[arg(long)]
    pub force: bool,
}

#[derive(Args)]
pub struct NewArgs {
    /// Where to write the formatted image.
    pub output: PathBuf,
    /// `single` is the 35-track, 10-sector format a stock Model I writes; `double` is
    /// the 18-sector one a doubler writes.
    #[arg(long, default_value = "single")]
    pub density: String,
    /// Cylinders to format. Thirty-five is what TRSDOS writes; forty is as far as a
    /// common Model I drive can step.
    #[arg(long, default_value_t = 35)]
    pub tracks: u8,
    /// Heads. A Model I with a stock DOS cannot reach side 1 at all, so two sides makes
    /// a valid container that no emulated software can read — useful for exercising JV3
    /// and DMK, not for making a disk to use.
    #[arg(long)]
    pub sides: Option<u8>,
    /// Sectors a track. Ten fits a single-density revolution and eighteen a
    /// double-density one; more than that is refused rather than silently written over
    /// the sectors already there.
    #[arg(long)]
    pub sectors: Option<u8>,
    /// The number the first sector carries in its ID field. TRSDOS numbers single
    /// density from 0 and double density from 1, which is a property of the format
    /// rather than the hardware.
    #[arg(long)]
    pub first_sector: Option<u8>,
    /// How far apart consecutively numbered sectors sit. A real TRSDOS 2.3 disk lays
    /// track 0 out as 0, 5, 1, 6, 2 … — an interleave of 2.
    #[arg(long)]
    pub interleave: Option<u8>,
    /// Container. Defaults to whatever the output extension says, and to DMK for a
    /// double-density disk, which is the only container that can hold everything.
    #[arg(long)]
    pub format: Option<String>,
    /// Overwrite the output if it is already there.
    #[arg(long)]
    pub force: bool,
}

/// Put a new image at `path`.
///
/// Refused over one already there unless `--force` is given: `disk new` reports success
/// either way, so overwriting someone's work with a blank image would be silent as well
/// as unrecoverable, and naming the flag is what turns the refusal into an instruction.
/// The folder is made if it is not there yet, and the write goes through
/// `files::replace`, so a write cut short leaves the old file and a link left where the
/// image goes is replaced rather than written through. The same rules as the window's
/// and the agent's image writes, from the same place.
pub(crate) fn write_image(path: &Path, bytes: &[u8], force: bool, verb: &str) -> Result<()> {
    if !files::may_write(path, force) {
        bail!("{}", files::already_there(path, "--force", verb));
    }
    files::make_room(path)?;
    files::replace(path, bytes).with_context(|| format!("writing {}", path.display()))
}

pub fn disk(args: DiskArgs) -> Result<()> {
    match args.op {
        DiskOp::Info(a) => info(a),
        DiskOp::Convert(a) => convert(a),
        DiskOp::New(a) => new(a),
    }
}

fn read(path: &Path) -> Result<(Format, DiskImage)> {
    Ok(trs80_host::DiskHost::read(path)?)
}

/// Containers are chosen by extension here — unlike *reading*, where the format is
/// always sniffed, because a file's name says nothing about what is in it.
fn format_of(path: &Path) -> Option<Format> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension)
}

fn info(a: InfoArgs) -> Result<()> {
    let (format, image) = read(&a.input)?;
    let (mut sectors, mut fm, mut mfm, mut bad_id, mut bad_data) = (0, 0, 0, 0, 0);
    let mut deleted = 0;

    for t in 0..image.tracks() {
        for s in 0..image.sides() {
            let Some(track) = image.track(t, s) else {
                continue;
            };
            for i in 0..track.idams.len() {
                let Some(f) = track.sector_at(i) else {
                    continue;
                };
                sectors += 1;
                match f.density {
                    Density::Single => fm += 1,
                    Density::Double => mfm += 1,
                }
                if f.id_crc_error {
                    bad_id += 1;
                } else if track.data_crc_error(&f) {
                    bad_data += 1;
                }
                if let Some((_, dam)) = f.dam {
                    if dam != trs80_disk::Dam::Fb {
                        deleted += 1;
                    }
                }
                if a.sectors {
                    println!(
                        "  track {t:>2} side {s} sector {:>3}  {:>4} bytes  {}  {}{}{}",
                        f.id.sector,
                        f.id.len(),
                        match f.density {
                            Density::Single => "FM ",
                            Density::Double => "MFM",
                        },
                        f.dam.map_or("no data", |(_, d)| match d {
                            trs80_disk::Dam::Fb => "FB",
                            trs80_disk::Dam::Fa => "FA",
                            trs80_disk::Dam::F9 => "F9",
                            trs80_disk::Dam::F8 => "F8",
                        }),
                        if f.id_crc_error { "  ID CRC BAD" } else { "" },
                        if !f.id_crc_error && track.data_crc_error(&f) {
                            "  DATA CRC BAD"
                        } else {
                            ""
                        },
                    );
                }
            }
        }
    }

    println!("{}", a.input.display());
    println!("  container    {}", format.name());
    println!("  tracks       {}", image.tracks());
    println!("  sides        {}", image.sides());
    println!("  sectors      {sectors} ({fm} FM, {mfm} MFM)");
    println!("  marks        {deleted} not FB");
    println!(
        "  write        {}",
        if image.write_protected() {
            "protected"
        } else {
            "enabled"
        }
    );
    if bad_id > 0 || bad_data > 0 {
        println!("  bad CRCs     {bad_id} ID, {bad_data} data");
    } else {
        println!("  bad CRCs     none");
    }
    Ok(())
}

fn convert(a: ConvertArgs) -> Result<()> {
    let (from, image) = read(&a.input)?;
    let to = format_of(&a.output).ok_or_else(|| {
        anyhow::anyhow!(
            "{}: name it .jv1, .jv3 or .dmk so there is no doubt which container to write",
            a.output.display()
        )
    })?;
    // The refusals are the useful part: JV1 cannot hold double density or a second
    // side, and saying so beats writing a disk that has quietly lost half of itself.
    let bytes = to
        .write(&image)
        .map_err(|e| anyhow::anyhow!("cannot write {}: {e}", to.name()))?;
    write_image(&a.output, &bytes, a.force, "overwrite")?;
    println!(
        "{} ({}) -> {} ({}), {} bytes",
        a.input.display(),
        from.name(),
        a.output.display(),
        to.name(),
        bytes.len()
    );
    Ok(())
}

fn new(a: NewArgs) -> Result<()> {
    let density = match a.density.to_ascii_lowercase().as_str() {
        "single" | "sd" | "fm" => Density::Single,
        "double" | "dd" | "mfm" => Density::Double,
        other => bail!("unknown density {other:?}; use single or double"),
    };
    // Every field defaults to the TRSDOS plan for the chosen density, so the common
    // case stays `trs80 disk new blank.dsk` and each flag overrides one axis.
    let base = match density {
        Density::Single => Layout::TRSDOS_SD,
        Density::Double => Layout::TRSDOS_DD,
    };
    let layout = Layout {
        tracks: a.tracks,
        sides: a.sides.unwrap_or(base.sides),
        sectors: a.sectors.unwrap_or(base.sectors),
        first_sector: a.first_sector.unwrap_or(base.first_sector),
        interleave: a.interleave.unwrap_or(base.interleave),
        ..base
    };
    // Before anything is written. `format_track` pads to the track capacity and never
    // refuses, so an over-long track used to be written with its surplus sectors landing
    // on the ones already there and every CRC checking out.
    layout
        .validate()
        .map_err(|e| anyhow::anyhow!("cannot format that disk: {e}"))?;
    let format = match a.format.as_deref() {
        // Case-insensitive, like every other container name the CLI takes: `--format JV1`
        // was refused where `.JV1` on a filename was not.
        // The list is the catalogue's, so a container added there is offered here.
        Some(name) => crate::pick(
            "container",
            name,
            &Format::ALL,
            Format::from_extension,
            Format::extension,
        )?,
        None => format_of(&a.output).unwrap_or(match density {
            Density::Single => Format::Jv1,
            Density::Double => Format::Dmk,
        }),
    };
    let image = trs80_disk::geometry::blank_image(&layout);
    let bytes = format
        .write(&image)
        .map_err(|e| anyhow::anyhow!("cannot write {}: {e}", format.name()))?;
    write_image(&a.output, &bytes, a.force, "overwrite")?;
    println!(
        "{}: {} tracks{} of {} {} sectors, {} ({} bytes)",
        a.output.display(),
        layout.tracks,
        if layout.sides > 1 {
            format!(" x {} sides", layout.sides)
        } else {
            String::new()
        },
        layout.sectors,
        match density {
            Density::Single => "single-density",
            Density::Double => "double-density",
        },
        format.name(),
        bytes.len()
    );
    // The summary above describes the disk, and on a double-density one it describes
    // all but a track of it: track 0 is written in FM so the FD1771 can read the boot
    // sector at power-on, which is what a real doubler does too.
    if density == Density::Double {
        println!(
            "  track 0 is single-density with {} sectors, so a boot ROM can read it",
            trs80_disk::geometry::Layout::TRSDOS_SD.sectors
        );
    }
    // A blank disk is a surface, not a filesystem. The old wording only mentioned
    // booting, while the thing people actually hit is a DOS refusing to *write* to it.
    println!(
        "  (formatted but empty: no directory and no operating system. Nothing will \
         boot from it, and a DOS will refuse to write to it until you FORMAT it from \
         inside the machine.)"
    );
    Ok(())
}
