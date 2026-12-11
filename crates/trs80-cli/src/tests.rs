use super::*;
use crate::machine::charset_numbers;
use crate::presets::modifications;
use crate::run::type_timeout;
use crate::run::wait_request;
use crate::run::RUN_WAIT_MS;
use crate::serve::link_line;
use crate::session::load_kind;
#[cfg(feature = "gui")]
use crate::session::unsaved_disks_said;

/// A wildcard bind is no address a browser can open, so its line says what to put there;
/// a loopback link is pasted as it is.
#[test]
fn a_wildcard_bind_says_to_put_this_machines_address_in() {
    let any: std::net::SocketAddr = "0.0.0.0:8080".parse().unwrap();
    let line = link_line(any, Some("abc"));
    assert!(
        line.starts_with("http://0.0.0.0:8080/?token=abc "),
        "{line}"
    );
    assert!(line.contains("this machine's address"), "{line}");
    let here: std::net::SocketAddr = "127.0.0.1:8080".parse().unwrap();
    assert_eq!(
        link_line(here, None),
        "http://127.0.0.1:8080 — live screen and POST /tool"
    );
}

/// `--doubler` is described by the names the settings file and the window print:
/// `radioshack`, which `tandy` also reads as. The help said `PERCOM|TANDY`.
#[test]
fn the_doubler_help_names_what_is_printed() {
    use clap::CommandFactory;
    let help = Cli::command()
        .find_subcommand_mut("run")
        .unwrap()
        .render_long_help()
        .to_string();
    assert!(help.contains("NONE|PERCOM|RADIOSHACK"), "{help}");
    assert!(!help.contains("PERCOM|TANDY"), "{help}");
}

/// A run whose randomness failed has no token, and its link carries none.
#[test]
fn a_run_with_no_token_prints_no_token_link() {
    let any = "0.0.0.0:8080".parse().unwrap();
    assert!(!link_line(any, Some("")).contains("?token="));
    assert!(link_line(any, Some("abc")).contains("?token=abc"));
}

/// `presets` describes the lowercase modification as every front end does, from the core: it
/// said "a seventh bit of video RAM", where the core said an eighth.
#[test]
fn presets_says_the_modification_as_the_core_does() {
    let said = modifications()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        said.contains(trs80_core::config::LOWERCASE_MOD_IS),
        "{said}"
    );
    assert!(!said.contains("seventh"), "{said}");
}

/// The help says what a person needs. Rationale written for the next programmer showed up
/// in `--help`: `base()`, `default_value`, why `--media-dir` is `global`. `tool` said it
/// sends one call and takes several, `--speed` left out `pause`, and four file flags showed
/// their field names for a value.
#[test]
fn the_help_speaks_to_a_person() {
    use clap::CommandFactory;
    let mut top = Cli::command();
    let mut said = vec![top.render_long_help().to_string()];
    for sub in ["run", "media", "tool", "serve", "asm"] {
        said.push(
            top.find_subcommand_mut(sub)
                .unwrap()
                .render_long_help()
                .to_string(),
        );
    }
    let said = said.join("\n");
    for leak in [
        "base()",
        "default_value",
        "`global`",
        "Without that, a settings file",
    ] {
        assert!(!said.contains(leak), "--help explains the code: {leak:?}");
    }
    assert!(
        !said.contains("Send one tool call"),
        "tool takes several calls"
    );
    let run = top.find_subcommand_mut("run").unwrap();
    let speed = run
        .get_arguments()
        .find(|a| a.get_id() == "speed")
        .and_then(|a| a.get_help())
        .map(|h| h.to_string())
        .unwrap_or_default();
    assert!(speed.contains("pause"), "{speed}");
    for flag in ["charset", "basic", "type_basic", "png"] {
        let named = run
            .get_arguments()
            .find(|a| a.get_id() == flag)
            .and_then(|a| a.get_value_names().map(|v| v.to_vec()))
            .unwrap_or_default();
        assert!(!named.is_empty(), "--{flag} has no value name");
    }
}

/// A window that cannot open says what to use instead, from `mcp --gui` as from `gui`:
/// the first wrapped the toolkit's error with the advice, the second passed it bare.
#[cfg(feature = "gui")]
#[test]
fn a_window_that_cannot_open_says_what_to_use_instead() {
    let said = window_failed("no display").to_string();
    assert!(said.starts_with("no display"), "{said}");
    assert!(said.contains("could not open a window"), "{said}");
    assert!(said.contains("trs80 serve"), "{said}");
}

/// Every shared machine flag sits under a heading, in an order a person reads: the 30 of
/// them were one block in field order, `--save-disks` between `--disk0` and `--disk1`.
/// The top level, `run` and `serve` end with examples, and `asm` says the machine's flags
/// apply only with `--run`.
#[test]
fn the_machine_flags_are_grouped_and_the_help_has_examples() {
    use clap::CommandFactory;
    let mut top = Cli::command();
    let shared = MachineArgs::augment_args(clap::Command::new("x"));
    let headings: Vec<&str> = shared
        .get_arguments()
        .filter(|a| a.get_id() != "help")
        .map(|a| {
            a.get_help_heading()
                .unwrap_or_else(|| panic!("--{} has no heading", a.get_id()))
        })
        .collect();
    for wanted in [
        "Machine",
        "ROMs and character sets",
        "Tapes and disks",
        "Peripherals",
        "Folders and sandbox",
        "Settings",
    ] {
        assert!(headings.contains(&wanted), "no {wanted:?} heading");
    }

    let run = top
        .find_subcommand_mut("run")
        .unwrap()
        .render_long_help()
        .to_string();
    let at = |flag: &str| {
        run.find(flag)
            .unwrap_or_else(|| panic!("{flag} not in run --help"))
    };
    assert!(
        at("--disk3") < at("--save-disks"),
        "--save-disks is not after --disk3"
    );
    assert!(run.contains("Examples:"), "{run}");

    let serve = top
        .find_subcommand_mut("serve")
        .unwrap()
        .render_long_help()
        .to_string();
    assert!(serve.contains("Examples:"), "{serve}");
    let asm = top
        .find_subcommand_mut("asm")
        .unwrap()
        .render_long_help()
        .to_string();
    assert!(asm.contains("only with --run"), "{asm}");
    let whole = Cli::command().render_long_help().to_string();
    assert!(whole.contains("Examples:"), "{whole}");
}

#[test]
fn shell_escapes_become_control_characters() {
    assert_eq!(unescape(r"PRINT 1\n"), "PRINT 1\n");
    assert_eq!(unescape(r"a\tb"), "a\tb");
    assert_eq!(unescape(r"back\\slash"), "back\\slash");
    assert_eq!(unescape(r"\q"), r"\q", "unknown escapes pass through");
}

#[test]
fn ram_size_implies_the_expansion_interface() {
    let args = MachineArgs {
        ram: Some("48k".into()),
        ei: None,
        ..Default::default()
    };
    let cfg = args.config().unwrap();
    assert!(cfg.has_ei(), "48K has to be on the EI bus");
    assert!(cfg.validate().is_ok());
}

/// The flags that imply hardware on the Expansion Interface have to work on every
/// preset, not only on one that already has an interface.
///
/// Two early returns used to skip the code that fits them, so on `base-4k`,
/// `base-16k` and `ei-16k` these parsed, did nothing at all, and exited 0 — while
/// their help text promised otherwise ("Fits a floppy controller if the preset has
/// none", "Implies a controller", "Fit the RS-232 card").
#[test]
fn the_flags_that_imply_hardware_fit_it_on_any_preset() {
    let disked = MachineArgs {
        preset: Some("base-16k".into()),
        disk0: Some("a.jv1".into()),
        ..Default::default()
    };
    let cfg = disked.config().unwrap();
    assert!(cfg.has_ei(), "--disk0 has to bring an interface with it");
    assert!(cfg.ei.unwrap().disk.fitted, "--disk0 fitted no controller");

    let doubled = MachineArgs {
        preset: Some("base-16k".into()),
        doubler: Some("percom".into()),
        ..Default::default()
    };
    let ei = doubled
        .config()
        .unwrap()
        .ei
        .expect("--doubler implies an EI");
    assert!(ei.disk.fitted, "--doubler fitted no controller");
    assert_eq!(ei.disk.doubler, Doubler::Percom);

    let wired = MachineArgs {
        preset: Some("base-16k".into()),
        serial: Some("loopback".into()),
        ..Default::default()
    };
    let ei = wired.config().unwrap().ei.expect("--serial implies an EI");
    assert!(ei.rs232, "--serial fitted no card");

    // A 4K machine too — the smallest preset there is.
    let tiny = MachineArgs {
        preset: Some("base-4k".into()),
        disk0: Some("a.jv1".into()),
        ..Default::default()
    };
    assert!(tiny.config().unwrap().ei.unwrap().disk.fitted);
}

/// `--lowercase` is what `--preset ei-48k-lowercase` used to be, on any machine.
///
/// The preset was retired because it named a modification, not a machine: it said
/// exactly what the flag says, and only for 48K. This is the proof the flag is a
/// replacement rather than a near-miss — and that someone who types the retired
/// name is told where it went instead of being handed a list without it.
#[test]
fn the_lowercase_flag_replaces_the_preset_it_retired() {
    let modded = MachineArgs {
        preset: Some("ei-48k".into()),
        lowercase: Some(true),
        ..Default::default()
    };
    let cfg = modded.config().unwrap();
    assert!(cfg.lowercase_mod);
    assert_eq!(cfg.ram, trs80_core::RamSize::K48);
    assert!(cfg.has_ei());

    // And on a machine the preset could never describe.
    let small = MachineArgs {
        preset: Some("base-16k".into()),
        lowercase: Some(true),
        ..Default::default()
    };
    assert!(small.config().unwrap().lowercase_mod);

    let retired = MachineArgs {
        preset: Some("ei-48k-lowercase".into()),
        ..Default::default()
    };
    let err = format!("{:#}", retired.config().unwrap_err());
    assert!(err.contains("--preset ei-48k --lowercase"), "{err}");
}

/// `--ei false` says there is no interface, and these flags need one to sit on.
/// Accepting both and honouring one is how the silence above happened.
#[test]
fn asking_for_disk_hardware_with_no_interface_is_refused() {
    for args in [
        MachineArgs {
            ei: Some(false),
            disk0: Some("a.jv1".into()),
            ..Default::default()
        },
        MachineArgs {
            ei: Some(false),
            doubler: Some("percom".into()),
            ..Default::default()
        },
        MachineArgs {
            ei: Some(false),
            serial: Some("loopback".into()),
            ..Default::default()
        },
    ] {
        let e = args.config().expect_err("must be refused").to_string();
        assert!(e.contains("--ei false says there is none"), "{e}");
    }
}

/// `--preset` over a saved machine takes the preset's RAM and bus and keeps what fits any
/// machine, as the window's preset list does. It started from the bare preset, so a saved
/// lowercase modification or RAM fill went whenever a preset was named.
#[test]
fn a_preset_over_a_saved_machine_keeps_what_fits_any_machine() {
    let saved = MachineConfig {
        lowercase_mod: true,
        ram_fill: trs80_core::RamFill::Pattern(0xE5),
        ..MachineConfig::base_16k()
    };
    let args = MachineArgs {
        preset: Some("ei-48k".into()),
        settings: Some(trs80_host::Settings {
            machine: (&saved).into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let cfg = args.config().unwrap();
    assert_eq!(cfg.ram, trs80_core::RamSize::K48);
    assert!(cfg.ei.is_some());
    assert!(cfg.lowercase_mod, "the lowercase modification went");
    assert_eq!(cfg.ram_fill, trs80_core::RamFill::Pattern(0xE5));
    // With nothing saved, a preset is itself.
    let bare = MachineArgs {
        preset: Some("ei-48k-disk".into()),
        ..Default::default()
    };
    assert_eq!(bare.config().unwrap(), MachineConfig::ei_48k_disk());
}

/// A disk the settings remembered is left out by `--ei false`, not blamed on a flag. It was
/// refused as "--disk0..3 needs an Expansion Interface", for a flag nobody typed, so a
/// saved disk machine could not be started without one at all.
#[test]
fn no_interface_leaves_a_remembered_disk_out_rather_than_refusing() {
    let args = MachineArgs {
        ei: Some(false),
        settings: Some(saved_percom_with_a_disk()),
        ..Default::default()
    };
    let cfg = args
        .config()
        .expect("a remembered disk is not a typed flag");
    assert!(cfg.ei.is_none());
    assert_eq!(args.disks().unwrap(), [None, None, None, None]);
}

/// A settings file named by a relative `--config` is remembered by its full path, as the
/// field says, so a save later finds it whatever the directory is by then.
#[test]
fn a_relative_config_is_remembered_by_its_full_path() {
    let name = format!("settings-test-{}.toml", std::process::id());
    std::fs::write(&name, "").unwrap();
    let mut args = MachineArgs {
        config_file: Some(PathBuf::from(&name)),
        ..Default::default()
    };
    let loaded = args.load_settings(false);
    let _ = std::fs::remove_file(&name);
    loaded.unwrap();
    let path = args.settings_path.clone().unwrap();
    assert!(path.is_absolute(), "{}", path.display());
    assert!(path.ends_with(&name));
}

#[test]
fn asking_for_large_ram_without_an_expansion_interface_is_rejected() {
    let args = MachineArgs {
        ram: Some("48k".into()),
        ei: Some(false),
        ..Default::default()
    };
    assert!(args.config().unwrap().validate().is_err());
}

/// The extension table means the same thing in the window and on the command line.
///
/// This test used to live in `trs80-gui`, where it hard-coded the same table a third
/// time and compared `program_kind` against literals — it never touched `load_file`,
/// because `trs80-gui` cannot see it. Here both are in scope, so it is a real
/// cross-check: `load_file` now *calls* `Media::of_path`, and this pins the mapping
/// from what that returns onto the `kind` the agent is handed.
#[test]
fn every_extension_means_the_same_thing_to_both_tables() {
    for (name, kind) in [
        ("prog.asm", "asm"),
        ("prog.z80", "asm"),
        ("prog.bas", "bas"),
        ("prog.cmd", "cmd"),
        ("game.cas", "cas"),
        ("game.wav", "wav"),
        ("game.cpt", "cpt"),
    ] {
        assert_eq!(
            load_kind(Path::new(name)).unwrap(),
            kind,
            "{name} loads as the wrong kind"
        );
    }
}

/// And the ones with no loader say which, rather than being put in a deck.
#[test]
fn the_files_with_no_loader_each_say_why() {
    let raw = load_kind(Path::new("game.bin")).unwrap_err().to_string();
    assert!(raw.contains("no load address"), "{raw}");

    let disk = load_kind(Path::new("trsdos.dsk")).unwrap_err().to_string();
    assert!(disk.contains("--disk0"), "{disk}");

    let other = load_kind(Path::new("notes.txt")).unwrap_err().to_string();
    assert!(other.contains(".txt"), "{other}");

    let bare = load_kind(Path::new("README")).unwrap_err().to_string();
    assert!(bare.contains("without an extension"), "{bare}");
}

/// Parse a `run` command line and hand back its arguments.
fn run_args(extra: &[&str]) -> RunArgs {
    let mut argv = vec!["trs80", "run"];
    argv.extend_from_slice(extra);
    match Cli::try_parse_from(argv).expect("should parse").command {
        Some(Command::Run(a)) => a,
        _ => panic!("not a run command"),
    }
}
