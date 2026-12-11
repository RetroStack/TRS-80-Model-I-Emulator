//! Every row of Settings in one table: where it is, its title and its ⓘ, which the pages read
//! theirs from. The Search tab looks through it, by a row's title or by what its ⓘ says, and
//! `the_search_index_holds_every_row` holds it to what the pages draw.

use super::{Part, Tab};
use crate::form::section;
use std::sync::OnceLock;

/// What the Search tab holds: what is typed, and whether its field is to take the keyboard.
#[derive(Default)]
pub(crate) struct Search {
    pub(crate) query: String,
    pub(crate) focus: bool,
}

impl crate::App {
    /// Settings' Search tab: a field, and every row whose title or ⓘ holds what is typed in it,
    /// each with where it is. One taken, or Enter for the first, shows its page with the row lit
    /// for a moment.
    pub(super) fn settings_search_tab(&mut self, ui: &mut egui::Ui) {
        let margin = egui::Margin::symmetric(4, 2);
        let hint = "A setting's name, or what it does";
        let field = egui::TextEdit::singleline(&mut self.search.query)
            .hint_text(hint)
            .margin(margin)
            .desired_width(ui.available_width() - margin.sum().x);
        let field = ui.add(field);
        let typed = self.search.query.clone();
        field.widget_info(|| {
            let mut said = egui::WidgetInfo::text_edit(true, "", &typed, hint);
            said.label = Some("Search Settings".to_owned());
            said
        });
        if std::mem::take(&mut self.search.focus) {
            field.request_focus();
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(crate::form::SECTION_GAP);
        let found = find(&typed);
        if typed.trim().is_empty() {
            // Both systems' keys, as the Input tab's reference names them.
            let said = "Type part of a setting's name, or of what it does. Cmd+F (Ctrl+F on \
                        Windows and Linux) comes here from any tab.";
            ui.add(egui::Label::new(said).wrap());
            return;
        }
        if found.is_empty() {
            ui.label("No settings match.");
            return;
        }
        let mut go = entered.then(|| found[0]);
        section(ui, None, None, crate::Focus::Takes, |rows| {
            for &entry in &found {
                rows.full(|ui| {
                    ui.label(entry.title);
                    let right = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(right, |ui| {
                        let place = entry.place();
                        let ink = crate::theme::accent(ui.visuals());
                        let link = egui::Button::new(egui::RichText::new(&place).color(ink));
                        let link = ui.add(link.frame(false));
                        let name = format!("{}, {place}", entry.title);
                        link.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                        });
                        if link.clicked() {
                            go = Some(entry);
                        }
                    });
                });
            }
        });
        if let Some(entry) = go {
            self.tab = entry.tab;
            if let Some(part) = entry.part {
                self.parts.set(part);
            }
            crate::form::find_row(ui.ctx(), entry.title);
        }
    }
}

/// One row: the tab and part it is on, its title, and its ⓘ when it has one.
pub(crate) struct Entry {
    pub(crate) tab: Tab,
    pub(crate) part: Option<Part>,
    pub(crate) title: &'static str,
    pub(crate) info: Option<String>,
}

impl Entry {
    /// Where it is, as a person reads it: "Machine › Model", or "Display".
    pub(crate) fn place(&self) -> String {
        match self.part {
            Some(part) => format!("{} › {}", self.tab.title(), part.title()),
            None => self.tab.title().to_owned(),
        }
    }
}

/// Every row, in the order the pages show them.
pub(crate) fn index() -> &'static [Entry] {
    static ROWS: OnceLock<Vec<Entry>> = OnceLock::new();
    ROWS.get_or_init(rows)
}

/// The ⓘ of the row titled `title`, for the page that draws it.
pub(crate) fn info(title: &str) -> Option<&'static str> {
    index()
        .iter()
        .find(|e| e.title == title)
        .and_then(|e| e.info.as_deref())
}

/// The rows whose title or ⓘ holds `query`, ignoring case: those found by their title first.
pub(crate) fn find(query: &str) -> Vec<&'static Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let holds = |text: &str| text.to_lowercase().contains(&query);
    let titled = index().iter().filter(|e| holds(e.title));
    let told = (index().iter()).filter(|e| !holds(e.title) && e.info.as_deref().is_some_and(holds));
    titled.chain(told).collect()
}

fn rows() -> Vec<Entry> {
    use Part::*;
    use Tab::*;
    let row = |tab, part, title, info: Option<&str>| Entry {
        tab,
        part,
        title,
        info: info.map(str::to_owned),
    };
    let printers = [
        crate::settings::model::Printer::None,
        crate::settings::model::Printer::Fitted,
        crate::settings::model::Printer::Capturing,
    ];
    let printer = format!(
        "{}. What it printed is on the Storage pane.",
        printers.map(|p| p.describe()).join("; ")
    );
    let lowercase = format!(
        "{}. Fits any machine, which is why it is not a preset.",
        trs80_core::config::LOWERCASE_MOD_IS
    );
    let carries = format!("{} all live on it.", trs80_core::config::EI_CARRIES);
    vec![
        row(
            General,
            None,
            "Save These Settings",
            Some(
                "The machine, the folders, the picture, the sound and what is loaded. A \
                 command-line flag always beats the file.",
            ),
        ),
        row(
            General,
            None,
            "Write Disks with Unsaved Changes Back to Their Files",
            Some(
                "The same write-back the Storage pane's Write Back does, run on the way out: \
                 what --save-disks does on the command line.",
            ),
        ),
        row(
            General,
            None,
            "Disk Images",
            Some("Searched first, in the order --disk-dir uses."),
        ),
        row(
            General,
            None,
            "Media",
            Some("The tapes, disks and programs the Media pane (F8) lists: --media-dir."),
        ),
        row(
            Display,
            None,
            "Scanline Gaps",
            Some("Dims alternate raster lines, the way a photograph of the real tube looks."),
        ),
        row(
            Display,
            None,
            "Green Phosphor",
            Some("For anyone who had a monitor rather than a television."),
        ),
        row(
            Display,
            None,
            "Crisp Scaling",
            Some(
                "A whole number of host pixels per dot: sharper, at the cost of a border when \
                 the window is not a multiple of the raster.",
            ),
        ),
        row(
            Input,
            None,
            "Key Mode",
            Some(
                "Symbolic sends the character you typed, wherever it is on your keyboard. \
                 Positional sends the matrix key in the same place, for a game that reads the \
                 matrix directly.",
            ),
        ),
        row(Chat, None, "Provider", None),
        row(Chat, None, "Key", None),
        row(Chat, None, "Address", None),
        row(Chat, None, "Model", None),
        row(
            Machine,
            Some(Model),
            "Start From",
            Some(
                "A machine: how much RAM and what is on the bus. Modifications like the \
                 lowercase mod are kept.",
            ),
        ),
        row(
            Machine,
            Some(Model),
            "RAM",
            Some("Everything above 0x7FFF is on the Expansion Interface bus."),
        ),
        row(
            Machine,
            Some(Model),
            "Lowercase Modification",
            Some(&lowercase),
        ),
        row(
            Machine,
            Some(Model),
            "RAM at Power-On",
            Some(
                "Random is what a real machine holds at power-on, and what a program that \
                 reads uninitialised memory will trip over.",
            ),
        ),
        row(Machine, Some(Model), "Fill Byte", None),
        row(
            Machine,
            Some(Model),
            "Random Seed",
            Some("The same seed fills RAM the same way at every power-on."),
        ),
        row(
            Machine,
            Some(Expansion),
            "Expansion Interface",
            Some(&carries),
        ),
        row(
            Machine,
            Some(Expansion),
            "Real-Time Clock",
            Some(
                "A 40 Hz interrupt. Without it, and without the floppy controller, the Z80's \
                 INT line has no source at all.",
            ),
        ),
        row(Machine, Some(Expansion), "Parallel Printer", Some(&printer)),
        row(
            Machine,
            Some(Expansion),
            "RS-232 Card",
            Some(
                "The card itself, on ports E8–EB. What is on the other end is chosen on the \
                 Storage pane, or with --serial on the command line.",
            ),
        ),
        row(Machine, Some(Drives), "Floppy Controller", None),
        row(
            Machine,
            Some(Drives),
            "Doubler",
            Some("Double density, and the only route to side 1."),
        ),
        row(Machine, Some(Drives), "Drive 0", None),
        row(Machine, Some(Drives), "Drive 1", None),
        row(Machine, Some(Drives), "Drive 2", None),
        row(Machine, Some(Drives), "Drive 3", None),
        row(
            Video,
            Some(Roms),
            "Running",
            Some("The system ROM this machine runs, read at startup from the command line."),
        ),
        row(Video, Some(Roms), "ROM A", None),
        row(Video, Some(Roms), "ROM B", None),
        row(Video, Some(Roms), "Combined Image", None),
        row(Video, Some(Characters), "Character Generator", None),
        row(Video, Some(Characters), "Second Generator", None),
        row(
            Video,
            Some(Options),
            "Jumper JP4/JP5",
            Some("Which generator is wired up, or whether port FF chooses."),
        ),
        row(
            Video,
            Some(Options),
            "Wide Mode",
            Some(
                "32 double-width columns, which some programs switch to: port FF bit 3 is \
                 honoured.",
            ),
        ),
        row(
            Video,
            Some(Options),
            "Glyph First Line",
            Some(
                "Which of the twelve scanlines of a cell the eight glyph rows start on. 0 is \
                 top-aligned, which leaves the inter-line gap real hardware shows.",
            ),
        ),
    ]
}
