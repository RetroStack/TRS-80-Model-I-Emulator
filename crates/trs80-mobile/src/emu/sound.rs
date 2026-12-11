//! Sound: the audio path, switched on and off, and the samples the app pulls from it.

use super::*;

impl Emu {
    /// Open or close the audio path.
    ///
    /// Closed when a machine starts, and opened again by the app only if the person left sound
    /// on, which is what the sound lamp is for: a phone that made noise the first time it was
    /// opened would be the wrong default — and on
    /// a device with a silent switch, one that made noise anyway would be worse. "Why can
    /// I not hear anything" has a visible answer in the status row.
    ///
    /// The cassette-port *capture* runs either way, so a recording still works and the
    /// app can still say what was played with the sound off.
    pub fn set_audio(&mut self, on: bool) -> Result<(), String> {
        if on == self.audio_on() {
            return Ok(());
        }
        if on {
            self.port.ring().flush();
            self.plug_audio();
        } else {
            self.session.with(|c| c.set_audio(None));
        }
        self.port.set_on(on);
        Ok(())
    }

    /// Give the machine the port's ring to play into.
    pub(super) fn plug_audio(&self) {
        let sink = RingSink(Arc::clone(self.port.ring()));
        self.session.with(|c| c.set_audio(Some(Box::new(sink))));
    }

    pub fn audio_on(&self) -> bool {
        self.port.on()
    }

    /// A share of the port the audio thread pulls from, for the app to take when sound starts.
    /// The audio thread pulls only through this, never through the machine: see [`AudioPort`].
    pub fn audio_port(&self) -> Arc<AudioPort> {
        Arc::clone(&self.port)
    }

    /// Fill an audio callback's buffer, as [`AudioPort::pull`]. For tests and the app's own
    /// thread; the audio thread pulls through [`audio_port`](Self::audio_port).
    pub fn pull_audio(&self, out: &mut [f32]) -> usize {
        self.port.pull(out)
    }

    /// Frames the machine produced faster than the device could take them.
    ///
    /// Not an error on its own: above 1x the machine always outruns a 44.1 kHz device,
    /// and the bridge's drift servo resamples to match within a fraction of a second.
    /// Worth showing only if it keeps climbing at 1x, which means the device is starved.
    pub fn audio_dropped(&self) -> u64 {
        if self.audio_on() {
            self.port.ring().dropped()
        } else {
            0
        }
    }
}
