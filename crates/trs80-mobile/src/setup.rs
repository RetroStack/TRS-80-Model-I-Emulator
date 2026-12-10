//! The phones' Setup, decided as the desktop's is.
//!
//! Each app edited the machine's JSON by hand, one control at a time, and knew none of the
//! desktop's rules: ticking the controller fitted no drive, and 48K without the Expansion
//! Interface was refused at Apply rather than fitting it. The doubler, the drives on the cable,
//! their tracks, the printer's capture, how RAM fills at power-on and wide mode could not be set
//! at all. Now an app sends one control's new value and gets back the machine it makes, by
//! [`trs80_host::setup`]'s rules, with a sentence for anything else that moved.

use serde_json::{json, Value};
use trs80_core::{Doubler, MachineConfig, RamFill};
use trs80_host::setup::{changes_between, Build, Edit, Model, Printer};

/// The switches Setup captions: the controls' own names, plus `drive0` and `drive` for the drive
/// on the cable that boots and the ones that do not.
const CAPTIONED: [&str; 8] = [
    "ei",
    "rtc",
    "rs232",
    "controller",
    "drive0",
    "drive",
    "lowercase",
    "allowWide",
];

/// What each switch is, a sentence under its name, the same on both phones.
fn caption(key: &str) -> &'static str {
    match key {
        // As the core says them, capitalised: see `trs80_core::config`.
        "ei" => {
            "RAM above 16K (addresses 8000 and up), the clock, the printer port, the floppy \
             controller and the RS-232 card all live on it"
        }
        "rtc" => "A 40 Hz interrupt — this machine's only interrupt source",
        "rs232" => "Ports E8 to EB",
        "controller" => {
            "An FD1771 at 37EC. With no disk in drive 0 the ROM waits for a boot sector for ever, \
             which is what the real machine does too"
        }
        "drive0" => "The one the ROM boots from",
        "drive" => "Another drive on the same cable",
        "lowercase" => {
            "Video RAM bit D6, which the stock board leaves out, and a character generator that \
             decodes it"
        }
        "allowWide" => {
            "Honour port FF bit 3: 32 double-width columns, which some programs switch to"
        }
        _ => "",
    }
}

/// The tracks a drive can have, as the desktop offers them.
use trs80_core::DRIVE_TRACKS as TRACKS;

/// What the printer choice is called on the wire.
fn printer_id(p: Printer) -> &'static str {
    match p {
        Printer::None => "none",
        Printer::Fitted => "fitted",
        Printer::Capturing => "capturing",
    }
}

fn track_label(tracks: u8) -> String {
    let what = match tracks {
        35 => " — what TRSDOS formats",
        40 => " — most Model I drives",
        77 => " — 8-inch",
        80 => " — quad density, 96 tpi",
        _ => "",
    };
    format!("{tracks} tracks{what}")
}

/// Every choice the Setup sheet offers that is not on or off, each as what to show and what to
/// send back. Static: it describes the build.
pub fn choices_json() -> String {
    let fills = [
        (RamFill::Zero, "zeroed"),
        (RamFill::Pattern(0xE5), "E5 throughout"),
        (
            RamFill::Random { seed: 1 },
            "random, as a real machine holds at power-on",
        ),
    ];
    let printers: Vec<Value> = [Printer::None, Printer::Fitted, Printer::Capturing]
        .iter()
        .map(|&p| json!({ "says": p.describe(), "value": printer_id(p) }))
        .collect();
    json!({
        "doublers": Doubler::ALL
            .iter()
            .map(|d| json!({ "says": d.describe(), "value": d }))
            .collect::<Vec<_>>(),
        "tracks": TRACKS
            .iter()
            .map(|&t| json!({ "says": track_label(t), "value": t }))
            .collect::<Vec<_>>(),
        "printers": printers,
        "ramFills": fills
            .iter()
            .map(|(f, says)| json!({ "says": says, "value": f }))
            .collect::<Vec<_>>(),
        "captions": CAPTIONED
            .iter()
            .map(|k| (k.to_string(), Value::from(caption(k))))
            .collect::<serde_json::Map<_, _>>(),
    })
    .to_string()
}

/// One control and its new value, as an app sends it: `{"field": …, "value": …, "drive": …}`.
struct Asked {
    field: String,
    value: Value,
    drive: usize,
    /// The machine that is running, when the sheet sends it: what the change count is against.
    from: Option<MachineConfig>,
}

impl Asked {
    fn of(edit: &str) -> Result<Asked, String> {
        let v: Value = serde_json::from_str(edit).map_err(|e| format!("not a control: {e}"))?;
        Ok(Asked {
            field: v["field"].as_str().unwrap_or("").to_string(),
            value: v["value"].clone(),
            drive: v["drive"]
                .as_u64()
                .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX)),
            from: serde_json::from_value(v["from"].clone()).ok(),
        })
    }
}

fn edit_of(asked: &Asked) -> Result<Option<Edit>, String> {
    let field = asked.field.as_str();
    let on = || {
        asked
            .value
            .as_bool()
            .ok_or_else(|| format!("{field} is on or off"))
    };
    let typed = |what: &str| format!("{field}: not {what}: {}", asked.value);
    let drive = || match asked.drive {
        n @ 0..=3 => Ok(n),
        n => Err(format!("there is no drive {n}; the drives are 0 to 3")),
    };
    Ok(Some(match field {
        "" | "none" => return Ok(None),
        "ram" => {
            Edit::Ram(serde_json::from_value(asked.value.clone()).map_err(|_| typed("a RAM size"))?)
        }
        "ei" => Edit::Ei(on()?),
        "rtc" => Edit::Rtc(on()?),
        "rs232" => Edit::Rs232(on()?),
        "controller" => Edit::Controller(on()?),
        "lowercase" => Edit::Lowercase(on()?),
        "allowWide" => Edit::AllowWide(on()?),
        "printer" => Edit::Printer(match asked.value.as_str() {
            Some("none") => Printer::None,
            Some("fitted") => Printer::Fitted,
            Some("capturing") => Printer::Capturing,
            _ => return Err(typed("none, fitted or capturing")),
        }),
        "doubler" => Edit::Doubler(
            serde_json::from_value(asked.value.clone()).map_err(|_| typed("a doubler"))?,
        ),
        "ramFill" => Edit::RamFill(
            serde_json::from_value(asked.value.clone()).map_err(|_| typed("a way to fill RAM"))?,
        ),
        "drivePresent" => Edit::DrivePresent(drive()?, on()?),
        "driveTracks" => {
            let tracks = asked
                .value
                .as_u64()
                .and_then(|t| u8::try_from(t).ok())
                .filter(|t| TRACKS.contains(t))
                .ok_or_else(|| typed("35, 40, 77 or 80"))?;
            Edit::DriveTracks(drive()?, tracks)
        }
        other => return Err(format!("no Setup control called {other:?}")),
    }))
}

/// Move one control on a machine being edited, by the desktop's rules: the machine it makes,
/// a sentence for anything else that moved with it, why it could not be built if it cannot,
/// and the printer as the sheet shows it. `edit` may be `{"field":"none"}`, which changes
/// nothing and answers the rest, for a sheet that has just opened.
///
/// It also names the preset the machine is, if it is one, so the sheet can mark it; and, given
/// the running machine as `from`, how many changes Apply would make, so its button can say so.
pub fn edit_config(config: &str, edit: &str) -> Result<String, String> {
    let config: MachineConfig =
        serde_json::from_str(config).map_err(|e| format!("not a machine: {e}"))?;
    let asked = Asked::of(edit)?;
    let mut model = Model::new(Build {
        config,
        ..Build::default()
    });
    if let Some(edit) = edit_of(&asked)? {
        model.set(edit);
    }
    let notes: Vec<String> = model
        .coercions()
        .iter()
        .map(|c| format!("{} — {}", c.what, c.why))
        .collect();
    let changes = asked.from.map_or(0, |from| {
        let running = Build {
            config: from,
            ..Build::default()
        };
        changes_between(&running, model.pending()).len()
    });
    Ok(json!({
        "config": model.config(),
        "notes": notes,
        "problem": model.can_apply().err().map(|e| e.to_string()),
        "printer": printer_id(model.printer()),
        "preset": model.matched_preset(),
        "changes": changes,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited(config: &MachineConfig, edit: Value) -> Value {
        let text = edit_config(&serde_json::to_string(config).unwrap(), &edit.to_string())
            .expect("an edit");
        serde_json::from_str(&text).unwrap()
    }

    /// The controller comes with a drive, as on the desktop, and says so. A phone fitted a
    /// controller with nothing on its cable, which has nowhere to put a disk.
    #[test]
    fn a_controller_comes_with_a_drive_and_says_so() {
        let out = edited(
            &MachineConfig::ei_48k(),
            json!({ "field": "controller", "value": true }),
        );
        assert_eq!(out["config"]["ei"]["disk"]["fitted"], true);
        assert_eq!(out["config"]["ei"]["disk"]["drives"][0]["present"], true);
        assert!(!out["notes"].as_array().unwrap().is_empty(), "{out}");
    }

    /// The answer names the preset the machine is, so the sheet can mark it, and counts the
    /// changes from the running machine, so Apply can say how many. Neither app marked the
    /// preset, and Apply never said how many changes were waiting.
    #[test]
    fn an_edit_names_the_preset_and_counts_the_changes() {
        let running = MachineConfig::base_16k();
        let out = edited(&running, json!({ "field": "none", "from": running }));
        assert_eq!(out["preset"], "base-16k");
        assert_eq!(out["changes"], 0);
        let out = edited(
            &running,
            json!({ "field": "ram", "value": "K48", "from": running }),
        );
        assert!(
            out["changes"].as_u64().unwrap() >= 2,
            "RAM and the interface: {out}"
        );
        let lower = edited(
            &running,
            json!({ "field": "lowercase", "value": true, "from": running }),
        );
        // A modification keeps the preset, as the desktop's picker does.
        assert_eq!(lower["preset"], "base-16k", "{lower}");
        assert_eq!(lower["changes"], 1);
        // Without `from`, nothing to count against.
        assert_eq!(edited(&running, json!({ "field": "none" }))["changes"], 0);
    }

    /// 48K on a bare machine fits the interface it lives on, rather than being refused at
    /// Apply.
    #[test]
    fn forty_eight_k_fits_the_interface() {
        let out = edited(
            &MachineConfig::base_16k(),
            json!({ "field": "ram", "value": "K48" }),
        );
        assert_eq!(out["config"]["ram"], "K48");
        assert!(out["config"]["ei"].is_object(), "{out}");
        assert!(out["problem"].is_null(), "{out}");
    }

    /// The controls a phone could not reach: the doubler, a drive's tracks, the printer's
    /// capture, RAM at power-on and wide mode.
    #[test]
    fn the_controls_the_phones_lacked_reach_the_machine() {
        let disk = MachineConfig::ei_48k_disk();
        let out = edited(&disk, json!({ "field": "doubler", "value": "Percom" }));
        assert_eq!(out["config"]["ei"]["disk"]["doubler"], "Percom");
        let out = edited(
            &disk,
            json!({ "field": "driveTracks", "drive": 1, "value": 80 }),
        );
        assert_eq!(out["config"]["ei"]["disk"]["drives"][1]["tracks"], 80);
        let out = edited(&disk, json!({ "field": "printer", "value": "capturing" }));
        assert_eq!(out["printer"], "capturing");
        assert_eq!(out["config"]["printer"], "Capture");
        let out = edited(
            &disk,
            json!({ "field": "ramFill", "value": { "Pattern": 229 } }),
        );
        assert_eq!(out["config"]["ram_fill"], json!({ "Pattern": 229 }));
        let out = edited(&disk, json!({ "field": "allowWide", "value": true }));
        assert_eq!(out["config"]["video"]["allow_wide"], true);
    }

    /// Nothing asked changes nothing, and says what the sheet shows of it.
    #[test]
    fn nothing_asked_answers_the_machine_as_it_is() {
        let out = edited(&MachineConfig::base_16k(), json!({ "field": "none" }));
        assert_eq!(out["config"]["ram"], "K16");
        assert_eq!(out["printer"], "none");
        assert!(out["notes"].as_array().unwrap().is_empty());
    }

    /// A drive past the fourth, a track count no drive has, and a control that does not exist
    /// are refused with what is wrong.
    #[test]
    fn what_is_not_a_control_is_refused() {
        let cfg = serde_json::to_string(&MachineConfig::ei_48k_disk()).unwrap();
        let ask = |edit: Value| edit_config(&cfg, &edit.to_string()).unwrap_err();
        assert!(
            ask(json!({ "field": "drivePresent", "drive": 7, "value": true }))
                .contains("no drive 7")
        );
        assert!(
            ask(json!({ "field": "driveTracks", "drive": 0, "value": 41 }))
                .contains("35, 40, 77 or 80")
        );
        assert!(ask(json!({ "field": "turbo", "value": true })).contains("turbo"));
    }

    /// The lowercase modification and the interface are said as every front end says them,
    /// from the core: the phones said "everything above 32K", where the window said RAM above
    /// 16K, and the mod was a seventh bit or an eighth, counted from either end.
    #[test]
    fn the_captions_say_what_every_front_end_says() {
        use trs80_core::config::{EI_CARRIES, LOWERCASE_MOD_IS};
        assert_eq!(
            caption("lowercase").to_lowercase(),
            LOWERCASE_MOD_IS.to_lowercase()
        );
        assert_eq!(
            caption("ei").to_lowercase(),
            format!("{EI_CARRIES} all live on it").to_lowercase()
        );
    }

    /// Every switch on a phone's Setup has a caption, served from here so both say the same.
    /// Android explained each option and iOS showed bare switches.
    #[test]
    fn every_switch_has_a_caption() {
        let choices: Value = serde_json::from_str(&choices_json()).unwrap();
        for key in CAPTIONED {
            let caption = choices["captions"][key].as_str().unwrap_or("");
            assert!(!caption.is_empty(), "{key} has no caption");
        }
    }

    /// Every choice offered is one an edit takes back.
    #[test]
    fn every_choice_offered_is_taken() {
        let choices: Value = serde_json::from_str(&choices_json()).unwrap();
        let disk = MachineConfig::ei_48k_disk();
        for (list, field) in [
            ("doublers", "doubler"),
            ("printers", "printer"),
            ("ramFills", "ramFill"),
        ] {
            for choice in choices[list].as_array().unwrap() {
                let out = edit_config(
                    &serde_json::to_string(&disk).unwrap(),
                    &json!({ "field": field, "value": choice["value"] }).to_string(),
                );
                assert!(out.is_ok(), "{field} {}: {out:?}", choice["value"]);
            }
        }
        for choice in choices["tracks"].as_array().unwrap() {
            let edit = json!({ "field": "driveTracks", "drive": 0, "value": choice["value"] });
            assert!(edit_config(&serde_json::to_string(&disk).unwrap(), &edit.to_string()).is_ok());
        }
    }
}
