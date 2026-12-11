//! What the window's tests share: a window over a real machine, a scratch folder, what the
//! status bar says, and the text of an accessibility tree.
//!
//! Each of these was written out by hand where it was first needed: the window eight times
//! across five files, the scratch folder and the status reader twice each, and the walk that
//! reads text out of the accessibility tree six times. The copies had started to differ in
//! small ways (one scratch folder was never created, another never
//! removed), which is the usual first step of copies drifting apart.

use crate::App;
use egui_kittest::kittest::{AccessKitNode, NodeT};
use egui_kittest::Harness;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use trs80_core::{MachineConfig, Roms};
use trs80_host::{MediaLibrary, Session, Settings, Speed};

/// A window over a real machine, built the way the real one is.
///
/// `App` needs a GL context to *paint*, not to be built, so what the window does with a click
/// can be driven from here rather than by clicking.
pub(crate) fn app(config: MachineConfig, speed: Speed) -> App {
    app_with(config, speed, Vec::new(), None)
}

/// [`app`], with a media library searching `media` and the settings written to `save_to`.
pub(crate) fn app_with(
    config: MachineConfig,
    speed: Speed,
    media: Vec<PathBuf>,
    save_to: Option<PathBuf>,
) -> App {
    let roms = Roms::embedded();
    let session = Session::spawn(config, roms.clone(), speed).expect("a machine thread");
    let mut app = App::new(
        session,
        &roms,
        MediaLibrary::from_dirs(media),
        Settings::default(),
        save_to,
    );
    app.chat = quiet_chat();
    app
}

/// A keychain that keeps nothing, for a window under test: the system's would be asked for a key
/// the moment Settings' Chat tab is drawn.
struct NoKeys;

impl crate::chat::Keys for NoKeys {
    fn get(&self, _: trs80_chat::providers::Provider) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn set(&self, _: trs80_chat::providers::Provider, _: &str) -> Result<(), String> {
        Err("a window under test keeps no keys".to_string())
    }
    fn forget(&self, _: trs80_chat::providers::Provider) -> Result<(), String> {
        Ok(())
    }
    // Named, so what the chat's settings say of it is the same on every system: with none, the
    // note on Linux says how to get a keyring.
    fn store(&self) -> Option<&'static str> {
        Some("the test keychain")
    }
}

/// The chat a window under test has: no keychain, no network, and every job run where it is
/// asked for, so nothing leaves the test.
fn quiet_chat() -> crate::chat::ChatTab {
    let offline: crate::chat::Transport =
        std::sync::Arc::new(|_, _| Err("a window under test is offline".to_string()));
    let saved = trs80_host::settings::Chat::default();
    crate::chat::ChatTab::new(&saved, offline, std::sync::Arc::new(NoKeys), true, None)
}

/// The window's look on the context a harness draws in, as the real window installs it when it
/// opens, with egui's own fonts. Called at the top of a harness's closure. The first frame gives
/// egui the fonts, which it takes from the next frame on; that frame installs the styles, which
/// name the bold family. Each asks for another frame, so a test that measures after `run`
/// measures the window people see.
pub(crate) fn themed(ui: &egui::Ui) {
    let id = egui::Id::new("testkit::themed");
    let stage = ui.ctx().data(|d| d.get_temp::<u8>(id).unwrap_or(0));
    match stage {
        0 => ui
            .ctx()
            .set_fonts(crate::theme::font_definitions(crate::theme::Fonts::Builtin)),
        1 => crate::theme::styles(ui.ctx()),
        _ => return,
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, stage + 1));
    ui.ctx().request_repaint();
}

/// Tab, pressed a few times, focuses nothing in the harness: the rule for the machine's window,
/// where a control holding the focus would take the keys from the machine.
pub(crate) fn tab_focuses_nothing<S>(harness: &mut egui_kittest::Harness<'_, S>) {
    harness.run();
    for _ in 0..4 {
        harness.key_press(egui::Key::Tab);
        harness.run();
        let focused = harness.ctx.memory(|m| m.focused());
        assert!(focused.is_none(), "Tab focused {focused:?}");
    }
}

/// What the status bar is saying, or nothing.
pub(crate) fn said(app: &App) -> String {
    app.status
        .as_ref()
        .map(|s| s.text.clone())
        .unwrap_or_default()
}

/// A scratch folder, created empty and removed when dropped.
///
/// The name carries the process and a counter as well as the caller's label, so two tests
/// that pick the same label cannot share a folder.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("trs80-gui-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("scratch directory");
        Scratch(p)
    }

    /// A tape file. The container only has to decode: what is on it does not matter to a
    /// test about which deck it lands in.
    pub(crate) fn tape(&self, name: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, vec![0u8; 512]).expect("write tape");
        p
    }

    /// A real blank disk surface, which `DiskHost::insert` will accept.
    pub(crate) fn disk(&self, name: &str) -> PathBuf {
        let p = self.0.join(name);
        let layout = trs80_disk::Layout::TRSDOS_SD;
        let image = trs80_disk::geometry::blank_image(&layout);
        let bytes = trs80_disk::Format::Jv1.write(&image).expect("encode");
        std::fs::write(&p, bytes).expect("write disk");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every node of the harness's accessibility tree, in order.
pub(crate) fn nodes<'h, S>(harness: &'h Harness<'_, S>) -> impl Iterator<Item = AccessKitNode<'h>> {
    harness
        .root()
        .children_recursive()
        .map(|n| n.accesskit_node())
}

/// Every word `keep` accepts, a line each: each node's label, then its value.
///
/// Both, because neither is a preference. A widget carries its caption as the label, but a
/// plain `ui.label` and a text box carry theirs as the value, and `ui.small` and
/// `ui.colored_label` put every word in a `TextRun` child, as that child's value.
pub(crate) fn text<S>(
    harness: &Harness<'_, S>,
    keep: impl Fn(&AccessKitNode<'_>) -> bool,
) -> String {
    let mut out = String::new();
    for node in nodes(harness).filter(|n| keep(n)) {
        for text in [node.label(), node.value()].into_iter().flatten() {
            out.push_str(&text);
            out.push('\n');
        }
    }
    out
}

/// What a drawn window holds, a line per node: its role, then its caption, its text, or a
/// picker's name and the choice it shows. What `tabs.snapshot` and `panes.snapshot` are made of.
pub(crate) fn describe<S>(harness: &Harness<'_, S>) -> String {
    use egui::accesskit::Role;
    let mut out = String::new();
    for node in nodes(harness) {
        // A `TextRun` is the text *inside* the `Label` above it, so it says
        // the same thing twice.
        if node.role() == Role::TextRun {
            continue;
        }
        // Widgets carry their caption as the label; a plain `ui.label` and a
        // text box carry it as the value. A picker carries both: its row's name
        // and the choice it shows.
        let text = match (node.label(), node.value()) {
            (Some(name), Some(choice)) if node.role() == Role::ComboBox => {
                format!("{name}: {choice}")
            }
            (label, value) => label.or(value).unwrap_or_default(),
        };
        let text = text.trim().replace('\n', " / ");
        if text.is_empty() {
            continue;
        }
        // The one line here that depends on the machine the test runs on:
        // the Storage pane's catalogue hint appears only when the selected
        // system is *not* on disk, and `DosLibrary::from_env` reads
        // `$TRS80_DISK_DIR`. Whoever has fetched LDOS would otherwise see
        // this test fail — the same hazard `tests/media.rs` removes the
        // environment for.
        if text.starts_with("Not here yet.") {
            continue;
        }
        out.push_str(&format!("  {:?} {text}\n", node.role()));
    }
    out
}

/// The label of every node `keep` accepts, in order.
pub(crate) fn labels<S>(
    harness: &Harness<'_, S>,
    keep: impl Fn(&AccessKitNode<'_>) -> bool,
) -> Vec<String> {
    nodes(harness)
        .filter(|n| keep(n))
        .filter_map(|n| n.label())
        .collect()
}

/// Every node, for [`text`] and [`labels`].
pub(crate) fn any(_: &AccessKitNode<'_>) -> bool {
    true
}

/// A button, for [`labels`].
pub(crate) fn button(n: &AccessKitNode<'_>) -> bool {
    n.role() == egui::accesskit::Role::Button
}
