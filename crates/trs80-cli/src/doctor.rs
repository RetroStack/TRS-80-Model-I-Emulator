//! `trs80 doctor`: what this computer gives the emulator, read and reported, nothing written.

use super::*;

#[derive(Args, Default)]
pub struct DoctorArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
}

/// `trs80 doctor`: gather what a run would use, and report it.
///
/// The settings file is read here rather than through `load_settings`, so a file that does
/// not read is a finding in the report rather than a line on stderr; a run passes it over,
/// and so does the rest of this.
pub(crate) fn doctor(mut a: MachineArgs) -> Result<()> {
    let settings = if a.no_config {
        Ok(None)
    } else if let Some(path) = a.config_file.clone() {
        match trs80_host::Settings::read(&path) {
            Ok(_) => Ok(Some(path)),
            Err(e) => Err((path, e.to_string())),
        }
    } else {
        match trs80_host::Settings::discover() {
            Ok(found) => Ok(found.map(|(path, _)| path)),
            Err(e) => Err((trs80_host::Settings::default_path(), e.to_string())),
        }
    };
    if settings.is_ok() {
        // What a run would take from it; a value it refuses is said on stderr, as a run
        // says it.
        let _ = a.load_settings(true);
    }
    let disks = a.dos_library();
    // The window's search path where there is a window; a headless build has only the one
    // agents are shown.
    #[cfg(feature = "gui")]
    let media = a.media_library();
    #[cfg(not(feature = "gui"))]
    let media = a
        .agent_media_library()
        .unwrap_or_else(|| trs80_host::MediaLibrary::from_dirs(Vec::new()));
    let facts = trs80_host::doctor::Facts {
        version: long_version(),
        settings,
        save_to: a.settings_path.clone(),
        disk_dirs: disks.dirs(),
        media_dirs: media.dirs(),
        user_dir: trs80_host::files::user_dir(),
        sound: sound_check(),
        rom: a.rom_source(),
    };
    print!("{}", trs80_host::doctor::report(&facts));
    Ok(())
}

/// Whether the default output device opens: briefly, then closed again.
pub(crate) fn sound_check() -> std::result::Result<String, String> {
    #[cfg(feature = "audio")]
    {
        trs80_audio::open()
            .map(|_| "the default output device opened".to_string())
            .map_err(|e| format!("no sound: {e}"))
    }
    #[cfg(not(feature = "audio"))]
    {
        Err("built without sound".to_string())
    }
}
