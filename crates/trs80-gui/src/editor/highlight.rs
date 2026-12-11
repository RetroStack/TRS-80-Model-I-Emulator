//! Colouring the source: a galley cached by content, rebuilt on a miss from spans cached by line, so
//! one keystroke re-lexes one line.

use super::*;

/// The two caches that make typing in a long file affordable.
#[derive(Default)]
pub(crate) struct Highlighter {
    /// One line's spans, keyed by a hash of the line's bytes. Two identical lines share an
    /// entry, which a source full of `\tRET` gets for free.
    pub(super) lines: HashMap<u64, Arc<Vec<hl::Span>>>,
    /// The whole document's galley, keyed by content, wrap width and the theme.
    pub(super) galley: Option<(u64, u32, bool, Arc<egui::Galley>)>,
    /// How many times a line has had to be re-classified. Read by a test, and by nothing
    /// else — the point is to be able to assert on work done rather than on elapsed time.
    #[cfg(test)]
    pub(crate) misses: usize,
}

/// A cap on the line cache, past which it is emptied rather than grown.
///
/// Keyed by content, so every edit to a line leaves the old version behind. An hour of typing
/// in a long file would otherwise accumulate every intermediate state of every line. Throwing
/// the lot away costs one full re-classify, which is the same work as opening the file.
pub(super) const MAX_LINES: usize = 8192;

impl Highlighter {
    /// Drop everything, for when the buffer is replaced wholesale.
    pub(super) fn forget(&mut self) {
        self.lines.clear();
        self.galley = None;
        #[cfg(test)]
        {
            self.misses = 0;
        }
    }

    /// The galley for `text`, laid out at `wrap`, built at most once per change.
    pub(super) fn layout(&mut self, ui: &egui::Ui, text: &str, wrap: f32) -> Arc<egui::Galley> {
        let key = hash(text.as_bytes());
        // Quantised, because a wrap width arrives as a float that jitters by a fraction of a
        // point as the window is resized, and an exact compare would miss every time.
        let width = wrap.max(0.0).round() as u32;
        let dark = ui.visuals().dark_mode;
        if let Some((k, w, d, g)) = &self.galley {
            if *k == key && *w == width && *d == dark {
                return g.clone();
            }
        }
        let job = self.job(ui, text);
        let galley = ui.fonts(|f| f.layout_job(job));
        self.galley = Some((key, width, dark, galley.clone()));
        galley
    }

    /// One section per classified run, over every line.
    pub(super) fn job(&mut self, ui: &egui::Ui, text: &str) -> LayoutJob {
        if self.lines.len() > MAX_LINES {
            self.lines.clear();
        }
        let font = egui::FontId::monospace(FONT);
        let plain = ui.visuals().text_color();
        let mut job = LayoutJob {
            text: text.to_owned(),
            // No word wrap. With it the gutter cannot line up with the text, and assembly is
            // written in columns that wrapping destroys.
            wrap: egui::text::TextWrapping {
                max_width: f32::INFINITY,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut at = 0usize;
        for line in text.split_inclusive('\n') {
            let bare = line.trim_end_matches(['\n', '\r']);
            let spans = self.spans(bare);
            let mut cut = at;
            for s in spans.iter() {
                let (start, end) = (at + s.start as usize, at + (s.start + s.len) as usize);
                // Whatever `hl` did not classify — whitespace — in the ordinary colour.
                if start > cut {
                    job.sections.push(section(cut..start, &font, plain));
                }
                job.sections.push(section(
                    start..end,
                    &font,
                    crate::theme::syntax(ui.visuals(), s.kind),
                ));
                cut = end;
            }
            let line_end = at + line.len();
            if line_end > cut {
                job.sections.push(section(cut..line_end, &font, plain));
            }
            at = line_end;
        }
        // A `LayoutJob` with no sections lays out nothing at all, which is not the same as
        // laying out an empty document.
        if job.sections.is_empty() {
            job.sections.push(section(0..text.len(), &font, plain));
        }
        job
    }

    /// One line's spans, classified at most once per distinct line.
    pub(super) fn spans(&mut self, line: &str) -> Arc<Vec<hl::Span>> {
        let key = hash(line.as_bytes());
        if let Some(found) = self.lines.get(&key) {
            return found.clone();
        }
        #[cfg(test)]
        {
            self.misses += 1;
        }
        let spans = Arc::new(hl::spans(line));
        self.lines.insert(key, spans.clone());
        spans
    }
}

pub(super) fn section(
    byte_range: std::ops::Range<usize>,
    font: &egui::FontId,
    colour: egui::Color32,
) -> egui::text::LayoutSection {
    egui::text::LayoutSection {
        leading_space: 0.0,
        byte_range,
        format: egui::TextFormat {
            font_id: font.clone(),
            color: colour,
            ..Default::default()
        },
    }
}

/// FNV-1a, which is all a cache key needs and is three lines rather than a dependency.
pub(super) fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moving the program counter costs no re-layout.
    ///
    /// The constraint this pins: the galley is cached on (content, wrap width, theme), so a current
    /// line encoded as a `LayoutSection` in the job would either freeze at whichever line was
    /// current when the galley was built, or — if the key were widened to include it — re-lay the
    /// whole document on every single step. Painting a shape instead costs nothing, and this test is
    /// what stops somebody "simplifying" it back into the layout.
    #[test]
    fn the_current_line_costs_no_relayout() {
        let mut h = Highlighter::default();
        let src = long_source();

        // Both layouts inside one closure, because the harness holds the borrow for its lifetime.
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui(|ui| {
                let first = h.layout(ui, &src, f32::INFINITY);
                let after_first = h.misses;
                assert!(after_first > 0, "the first layout does the work");

                // Again, as a step would: the same text, width and theme, with the machine
                // somewhere else entirely.
                let again = h.layout(ui, &src, f32::INFINITY);
                assert!(
                    Arc::ptr_eq(&first, &again),
                    "the very same galley, not an equal one"
                );
                assert_eq!(
                    h.misses, after_first,
                    "a repaint with the machine somewhere else must not re-classify anything"
                );
            });
        harness.run();
    }

    /// A source long enough to be worth caching: as many lines as the largest of the sample
    /// games, and shaped like real assembly.
    fn long_source() -> String {
        (0..2600)
            .map(|i| format!("L{i}:\tLD\tA,{}\t; step {i}\n", i % 256))
            .collect()
    }

    /// **The work assertion the whole cache exists for.** One keystroke must cost one line's
    /// worth of classifying, not the whole document's.
    ///
    /// Deliberately a count and not a stopwatch. A timing test on a 2,600-line file passes on
    /// a fast machine and flakes on a loaded CI runner, and it would not say *why* it was
    /// slow. This says exactly what went wrong: the number of lines re-read.
    #[test]
    fn one_keystroke_relexes_one_line() {
        let mut h = Highlighter::default();
        let doc = long_source();
        let lines: Vec<&str> = doc.lines().collect();

        for line in &lines {
            h.spans(line);
        }
        let opening = h.misses;
        assert_eq!(
            opening,
            lines.len(),
            "opening the file classifies every line"
        );

        // Walking it again touches nothing: scrolling, resizing and repainting are free.
        for line in &lines {
            h.spans(line);
        }
        assert_eq!(h.misses, opening, "a repaint must not re-classify anything");

        // Now type one character into one line in the middle, and walk the whole document
        // again the way a re-layout does.
        let mut edited = lines.clone();
        let typed = format!("{}X", lines[1300]);
        edited[1300] = &typed;
        for line in &edited {
            h.spans(line);
        }
        assert_eq!(
            h.misses,
            opening + 1,
            "one keystroke should cost one line, not {}",
            lines.len()
        );
    }

    /// Identical lines share one entry, which a source full of `RET` gets for nothing.
    #[test]
    fn identical_lines_are_classified_once() {
        let mut h = Highlighter::default();
        for _ in 0..500 {
            h.spans("\tRET");
        }
        assert_eq!(h.misses, 1);
    }

    /// The cache is keyed by content, so every edit leaves the old version behind. It has to
    /// be bounded or an hour of typing accumulates every intermediate state of every line.
    #[test]
    fn the_line_cache_is_bounded() {
        let mut h = Highlighter::default();
        // Enough distinct lines to go past the cap twice over.
        for i in 0..MAX_LINES * 2 + 100 {
            let line = format!("\tDEFB\t{i}");
            let key = hash(line.as_bytes());
            h.lines.insert(key, Arc::new(hl::spans(&line)));
            if h.lines.len() > MAX_LINES {
                // What `job` does at the top of every rebuild.
                h.lines.clear();
            }
        }
        assert!(h.lines.len() <= MAX_LINES + 1, "{}", h.lines.len());
    }

    /// Laying out a 2,600-line source builds a job whose sections tile the text exactly, and
    /// the second attempt reuses the galley.
    ///
    /// Section ranges that overlap or leave a gap are not a cosmetic problem: epaint indexes
    /// the string by them, so the failure is a panic in the paint rather than a wrong colour.
    /// This is the only test here that needs a real `Ui`, because a colour comes from the
    /// visuals and a galley comes from the font atlas.
    #[test]
    fn a_long_source_lays_out_with_its_sections_tiling_the_text() {
        let doc = long_source();
        let mut h = Highlighter::default();
        let checked = std::cell::Cell::new(false);

        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui(|ui| {
                let job = h.job(ui, &doc);
                // Exactly tiling: every section starts where the last one ended, and together
                // they cover the whole document.
                let mut at = 0usize;
                for s in &job.sections {
                    assert_eq!(s.byte_range.start, at, "a gap or overlap at {at}");
                    assert!(
                        s.byte_range.end > s.byte_range.start,
                        "an empty section at {at}"
                    );
                    at = s.byte_range.end;
                }
                assert_eq!(at, doc.len(), "the tail of the document is uncovered");

                // And the galley cache answers the second time without rebuilding.
                let first = h.layout(ui, &doc, 4000.0);
                let before = h.misses;
                let again = h.layout(ui, &doc, 4000.0);
                assert!(
                    Arc::ptr_eq(&first, &again),
                    "the same galley, not an equal one"
                );
                assert_eq!(h.misses, before, "a cache hit classifies nothing");
                checked.set(true);
            });
        harness.run();
        assert!(checked.get(), "the closure should have run");
    }
}
