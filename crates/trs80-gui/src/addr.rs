//! Address fields, read one way across the window.
//!
//! Every field a person types an address into reads it as [`parse_hex_addr`] does: bare hex,
//! or marked `0x`, `$`, `&H` or `h`. The debugger took bare hex only, Run from put `0x` in
//! front of whatever was typed, and the memory browser took every spelling, so one address
//! worked in one field and not the next. The assembler's Origin is the exception: it reads what the assembler reads,
//! where a bare number is decimal, and says what it made of it.

use trs80_agent::browse::parse_hex_addr;

/// What a `?` beside an address field says on hover.
pub(crate) const NOT_AN_ADDRESS: &str =
    "not a hex address (0000 to FFFF): 7D00, 0x7D00, $7D00 or 7D00h";

/// A field for a hex address. `at` follows the text whenever it reads as one. What does not is
/// left as typed, so a half-finished entry survives the next frame, with a `?` beside it that
/// says why on hover.
pub(crate) fn addr_field(
    ui: &mut egui::Ui,
    text: &mut String,
    at: &mut u16,
    width: f32,
) -> egui::Response {
    let edit = ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(width)
            .font(egui::TextStyle::Monospace)
            .hint_text("7D00"),
    );
    if edit.changed() {
        if let Some(v) = parse_hex_addr(text) {
            *at = v;
        }
    }
    unread_mark(ui, text);
    edit
}

/// The `?` beside an address field holding something that is not an address. An empty field
/// has none: nothing has been typed wrong.
pub(crate) fn unread_mark(ui: &mut egui::Ui, text: &str) {
    if !text.trim().is_empty() && parse_hex_addr(text).is_none() {
        ui.colored_label(crate::theme::warn(ui.visuals()), "?")
            .on_hover_text(NOT_AN_ADDRESS);
    }
}

/// Run from's address as the jump asks for it, `0x7D00`, from any spelling.
///
/// It put `0x` in front of whatever was typed, so `7D00h` and `$7D00` became `0x7D00h` and
/// `0x$7D00`, and the jump was refused with advice to add a marker that was already there.
pub(crate) fn run_from(typed: &str) -> Result<String, String> {
    parse_hex_addr(typed)
        .map(|a| format!("0x{a:04X}"))
        .ok_or_else(|| format!("run from {:?}: not a hex address, as in 7D00", typed.trim()))
}

/// What the assembler's Origin field reads as, to say beside it: a decimal origin as the hex it
/// is (`8000` assembles at 1F40h, which nothing said), or why it is not an origin, with `true`.
/// Nothing for an origin written in hex, or for none.
pub(crate) fn origin_note(typed: &str) -> Option<(String, bool)> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    match trs80_agent::encode::addr("origin", typed) {
        Ok(at) if typed.chars().all(|c| c.is_ascii_digit()) => {
            Some((format!("= {at:04X}h"), false))
        }
        Ok(_) => None,
        Err(e) => Some((e.to_string(), true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    #[test]
    fn run_from_takes_every_spelling_and_names_what_it_cannot() {
        for typed in ["7D00", "7D00h", "$7D00", "0x7D00", " 7d00 "] {
            assert_eq!(run_from(typed).as_deref(), Ok("0x7D00"), "{typed}");
        }
        assert_eq!(
            run_from("zz"),
            Err("run from \"zz\": not a hex address, as in 7D00".into())
        );
    }

    /// The Origin keeps the assembler's rule, where a bare number is decimal, and says so.
    #[test]
    fn the_origin_says_what_it_read() {
        assert_eq!(origin_note("8000"), Some(("= 1F40h".into(), false)));
        assert_eq!(origin_note("7D00h"), None);
        assert_eq!(origin_note(""), None);
        let (why, failed) = origin_note("70000").expect("out of range");
        assert!(failed && why.contains("beyond 0xFFFF"), "{why}");
        let (why, failed) = origin_note("zz").expect("unreadable");
        assert!(failed && why.contains("zz"), "{why}");
    }

    /// The field takes a marked address, and a field cleared stays cleared, with no `?`.
    #[test]
    fn an_address_field_takes_every_spelling() {
        let mut harness = Harness::builder().build_ui_state(
            |ui, (text, at): &mut (String, u16)| {
                ui.horizontal(|ui| addr_field(ui, text, at, 80.0));
            },
            (String::new(), 0u16),
        );
        harness.run();
        assert!(harness.query_by_label("?").is_none(), "nothing typed wrong");
        harness.get_by_role(Role::TextInput).focus();
        harness.run();
        harness.get_by_role(Role::TextInput).type_text("0x7D00");
        harness.run();
        assert_eq!(harness.state().1, 0x7D00);

        harness.state_mut().0 = "7D00g".into();
        harness.run();
        assert!(harness.query_by_label("?").is_some(), "a mistake is marked");
        assert_eq!(
            harness.state().1,
            0x7D00,
            "and the last good address stands"
        );
    }
}
