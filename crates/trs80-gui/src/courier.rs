//! Work the window hands to a thread of its own, and what comes back.
//!
//! The chat tab and the store tab each held this: a switch for tests, a channel pair, and a
//! thread that sends its result and asks for a frame. Only what travels differs.

use eframe::egui;
use std::sync::mpsc;

/// Runs work off the frame and brings its results back to it.
pub(crate) struct Courier<T> {
    /// Whether work is done in the frame that asked. Only tests do, so that what a frame shows
    /// does not depend on how quickly a thread ran.
    inline: bool,
    sent: mpsc::Sender<T>,
    came: mpsc::Receiver<T>,
    /// Asked to draw again when a thread brings something back: the latest frame's.
    repaint: Option<egui::Context>,
}

impl<T: Send + 'static> Courier<T> {
    pub(crate) fn new(inline: bool) -> Courier<T> {
        let (sent, came) = mpsc::channel();
        Courier {
            inline,
            sent,
            came,
            repaint: None,
        }
    }

    /// The frame being drawn, asked to draw again when a thread brings something back.
    pub(crate) fn frame(&mut self, ctx: &egui::Context) {
        self.repaint = Some(ctx.clone());
    }

    /// Do `work`: in a test, now, handing its result straight back; otherwise on a thread of
    /// its own, its result had from [`next`](Self::next) once it comes.
    pub(crate) fn run(&self, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        if self.inline {
            return Some(work());
        }
        let (sent, repaint) = (self.sent.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            let _ = sent.send(work());
            if let Some(ctx) = repaint {
                ctx.request_repaint();
            }
        });
        None
    }

    /// The next thing a thread has brought back, if one has.
    pub(crate) fn next(&self) -> Option<T> {
        self.came.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inline, the work is done in the frame that asked and handed straight back, so a test sees
    /// what it shows. On a thread, nothing comes back at once, and what the thread brought is
    /// had from `next` once it is there.
    #[test]
    fn work_runs_now_in_a_test_and_on_a_thread_otherwise() {
        let inline = Courier::new(true);
        assert_eq!(inline.run(|| 7), Some(7));
        assert_eq!(inline.next(), None);

        let threaded = Courier::new(false);
        assert_eq!(threaded.run(|| 8), None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let came = loop {
            if let Some(v) = threaded.next() {
                break v;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the thread never answered"
            );
            std::thread::yield_now();
        };
        assert_eq!(came, 8);
    }
}
