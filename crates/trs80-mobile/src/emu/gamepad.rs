//! The game pad: its layout, what each button holds, and holding and letting go.

use super::*;

impl Emu {
    /// How the pad is configured.
    pub fn pad(&self) -> &pad::Pad {
        &self.pad
    }

    /// Take a stored pad, put right anything that is not, and say what had to change.
    ///
    /// Releases whatever the old one was holding first. A remapped button whose key was never
    /// let go would stick down for ever, and the only way out would be to restart the app.
    ///
    /// A button whose key changed and whose label was only the old key's legend takes the new
    /// key's: see [`pad::Pad::carry_labels`].
    ///
    /// A pad with its profiles is a whole stored pad, handed back at launch. One without them is
    /// an edit from the sheet, which lands in the profile in use, the others kept as they are.
    pub fn set_pad(&mut self, json: &str) -> Vec<String> {
        self.pad_release();
        let whole = serde_json::from_str::<serde_json::Value>(json)
            .is_ok_and(|v| v.get("profiles").is_some());
        let (mut next, fixed) = pad::Pad::from_json_noted(json);
        next.carry_labels(&self.pad);
        if !whole {
            next.keep_profiles(&self.pad);
        }
        self.pad = next;
        fixed
    }

    /// Make, switch to, rename or delete a profile (`abi::PAD_PROFILE_*`), and say what was done
    /// or why not. Whatever the pad was holding is let go first: a switch changes every key.
    pub fn pad_profile(&mut self, op: i32, index: usize, name: &str) -> Result<String, String> {
        use crate::abi::{
            PAD_PROFILE_DELETE, PAD_PROFILE_NEW, PAD_PROFILE_RENAME, PAD_PROFILE_SWITCH,
        };
        self.pad_release();
        match op {
            PAD_PROFILE_NEW => self.pad.new_profile(name),
            PAD_PROFILE_SWITCH => self.pad.switch_profile(index),
            PAD_PROFILE_RENAME => self.pad.rename_profile(index, name),
            PAD_PROFILE_DELETE => self.pad.delete_profile(index),
            other => Err(format!("no profile action numbered {other}")),
        }
    }

    /// Where the thumb is on the stick, as a fraction of its radius from the centre.
    ///
    /// `dy` is negative upwards — screen coordinates, which is what both platforms' touch
    /// APIs hand over.
    pub fn pad_stick(&mut self, dx: f32, dy: f32) {
        let before = self.pad_lit();
        self.stick_held = self.pad.stick_mask(dx, dy, self.stick_held);
        self.change(before, self.pad_lit());
    }

    /// One of the buttons under the right thumb. `index` 0 is the bottom one.
    pub fn pad_button(&mut self, index: usize, down: bool) {
        if index >= self.pad.buttons.len() || index >= 64 {
            return;
        }
        let before = self.pad_lit();
        let bit = 1u64 << index;
        if down {
            self.buttons_down |= bit;
        } else {
            self.buttons_down &= !bit;
        }
        self.change(before, self.pad_lit());
    }

    /// A game controller's control pressed or let go, by its number (`abi::PAD_CONTROL_*`):
    /// what it posts is decided by how it is bound, in [`pad::ControllerState`].
    pub fn pad_control(&mut self, control: usize, down: bool) {
        let before = self.pad_lit();
        self.controller.control(&self.pad, control, down);
        self.change(before, self.pad_lit());
    }

    /// A game controller's axes, as [`pad::ControllerState::axes`] takes them.
    pub fn pad_axes(&mut self, axes: [f32; pad::AXES]) {
        let before = self.pad_lit();
        self.controller.axes(&self.pad, axes);
        self.change(before, self.pad_lit());
    }

    /// Everything the pad is holding, released, the controller's too. For a thumb that left the
    /// screen, a controller that went, and the app going to the background.
    pub fn pad_release(&mut self) {
        self.change(self.pad_lit(), 0);
        self.stick_held = 0;
        self.buttons_down = 0;
        self.controller.release();
    }

    /// What the pad is holding, for the app to draw pressed.
    ///
    /// Read back rather than tracked in the app, so what is drawn held is what is actually
    /// posted — including the second key of a diagonal, which no gesture handler would know
    /// about on its own.
    pub fn pad_lit(&self) -> u64 {
        let buttons = self
            .pad
            .buttons
            .iter()
            .enumerate()
            .filter(|&(n, _)| n < 64 && self.buttons_down & (1 << n) != 0)
            .fold(0, |keys, (_, b)| keys | 1u64 << (b.code & 63));
        self.stick_held | buttons | self.controller.keys
    }

    /// Post the difference between two masks, and nothing else.
    ///
    /// Only the edges: a stick held in one direction across a hundred frames posts one key
    /// down and, a hundred frames later, one key up. Re-posting every frame would work, but it
    /// would also mean the ROM's debounce saw a key being pressed sixty times a second.
    fn change(&self, from: u64, to: u64) {
        for code in 0..64u8 {
            let bit = 1u64 << code;
            if from & bit == to & bit {
                continue;
            }
            let Some(key) = keys::from_code(code) else {
                continue;
            };
            let down = to & bit != 0;
            self.session.post(move |c| {
                c.machine.post_input(
                    keys::Source::Pad.input(),
                    trs80_core::InputKind::Key { key, down },
                )
            });
        }
    }

    /// Everything currently held down, released.
    ///
    /// The app calls this when it loses focus. Without it, going to the background with a
    /// finger on a key leaves that key down for ever, and the machine comes back
    /// repeating it.
    pub fn release_all(&mut self) {
        // Every plane, not just the keyboard's. `ReleaseAll` clears the plane it is posted to
        // and leaves the others alone, so releasing only the keyboard's would bring the app
        // back from the background with the game pad still holding whatever it was holding.
        for source in keys::Source::ALL {
            let plane = source.input();
            self.session.post(move |c| {
                c.machine
                    .post_input(plane, trs80_core::InputKind::ReleaseAll)
            });
        }
        // And what the pad remembers holding: left set, the same direction or button pressed
        // again changed nothing, so it posted nothing.
        self.stick_held = 0;
        self.buttons_down = 0;
        self.controller.release();
    }
}
