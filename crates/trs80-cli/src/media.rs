//! `trs80 media` — what is in the folder, and where it looked.
//!
//! The sibling of `trs80 dos`, and the same two questions. `list` is what a picker will
//! show; `where` is the answer when it shows nothing, because "no media found" is only
//! useful next to the directories that were searched.
//!
//! Headless on purpose: this is how the crawl is checked on a build with no window, and
//! how an agent or a script sees the library without opening one.
//!
//! The search path is the window's: `--media-dir`, else the `media_dir` a settings file
//! saves (`./trs80.toml`, or the file `--config` names), then `$TRS80_MEDIA_DIR`, then
//! `./media`.

use anyhow::Result;
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use trs80_host::{Media, MediaLibrary};

#[derive(Args)]
pub struct MediaArgs {
    /// Look here first, before $TRS80_MEDIA_DIR and ./media. Before or after the
    /// subcommand alike.
    // `global` so `media --media-dir D list` and `media list --media-dir D` are the same
    // command, and nobody has to remember which.
    #[arg(long, value_name = "DIR", global = true)]
    media_dir: Option<PathBuf>,
    /// Read the saved folder from this file instead of looking for ./trs80.toml.
    #[arg(long = "config", value_name = "FILE", global = true)]
    config: Option<PathBuf>,
    /// Ignore any saved settings, including ./trs80.toml.
    #[arg(long, global = true)]
    no_config: bool,
    #[command(subcommand)]
    command: MediaCommand,
}

#[derive(Subcommand)]
enum MediaCommand {
    /// Every tape, disk and program on the search path.
    List,
    /// The directories searched, and what was found in each.
    Where,
}

/// The search path, and the settings file its first folder came from, when it came from one.
/// The flag wins over the saved folder, as it does in the window.
fn library(args: &MediaArgs) -> Result<(MediaLibrary, Option<PathBuf>)> {
    let saved = crate::saved_settings(args.config.as_deref(), args.no_config)?
        .and_then(|(file, s)| Some((s.folders.media_dir?, file)))
        .filter(|_| args.media_dir.is_none());
    if let Some(dir) = &args.media_dir {
        crate::warn_missing_media_dir(dir);
    }
    let first = args
        .media_dir
        .clone()
        .or_else(|| saved.as_ref().map(|(d, _)| d.clone()));
    let lib = MediaLibrary::from_env().with_dir_opt(first);
    Ok((lib, saved.map(|(_, file)| file)))
}

pub fn media(args: MediaArgs) -> Result<()> {
    let (lib, saved_in) = library(&args)?;
    match args.command {
        MediaCommand::List => list(&lib),
        MediaCommand::Where => where_(&lib, saved_in.as_deref()),
    }
}

fn list(lib: &MediaLibrary) -> Result<()> {
    let scan = lib.scan();
    if scan.items.is_empty() {
        println!("No media found. `trs80 media where` says where it looked.");
        return Ok(());
    }

    let width = scan
        .items
        .iter()
        .map(|i| i.label.chars().count())
        .max()
        .unwrap_or(0)
        .min(60);
    let mut group = "";
    for item in &scan.items {
        // A heading per kind, because the list is sorted by it and six containers of one
        // program otherwise read as six unrelated things.
        if item.media.tag() != group {
            group = item.media.tag();
            println!("\n{}s:", heading(&item.media));
        }
        println!(
            "  {:<width$}  {:>9}{}",
            item.label,
            human(item.bytes),
            match item.media.why_not() {
                Some(why) => format!("  — {why}"),
                None => String::new(),
            }
        );
    }
    if scan.truncated() {
        println!(
            "\nShowing {} of {}. Narrow --media-dir to see the rest.",
            scan.items.len(),
            scan.total
        );
    }
    if !scan.unreadable.is_empty() {
        println!("\nCould not be read:");
        for dir in &scan.unreadable {
            println!("  {}", dir.display());
        }
    }
    Ok(())
}

fn where_(lib: &MediaLibrary, saved_in: Option<&Path>) -> Result<()> {
    println!(
        "Media (--media-dir, else the media_dir a settings file saves; then ${}, then \
         ./media):",
        trs80_host::media::MEDIA_DIR_VAR
    );
    for (i, dir) in lib.dirs().iter().enumerate() {
        // Each directory scanned alone, so the count beside it is what *it* holds rather
        // than a share of a total.
        let here = MediaLibrary::from_dirs(vec![dir.clone()]).scan();
        let state = if !dir.is_dir() {
            String::from("not there")
        } else if here.total == 0 {
            String::from("nothing loadable")
        } else {
            format!("{} file(s)", here.total)
        };
        let state = match (i, saved_in) {
            (0, Some(file)) => format!("{state}  (saved in {})", file.display()),
            _ => state,
        };
        println!("  {:<50} {state}", dir.display());
    }

    // The other search path, named here because two directory conventions is exactly the
    // thing someone will confuse, and this is where they come to be un-confused.
    println!(
        "\nOperating-system images are a separate path (--disk-dir, then ${}, then\n\
         ./disks) and are looked up by name rather than crawled. `trs80 dos where`\n\
         prints it. Point both at one directory if you want one.",
        trs80_host::dos::DISK_DIR_VAR
    );
    Ok(())
}

fn heading(media: &Media) -> &'static str {
    match media {
        Media::Program(_) => "Program",
        Media::Tape => "Tape",
        Media::Disk => "Disk",
        Media::Raw => "Raw image",
        Media::Unknown(_) => "Other",
    }
}

fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
