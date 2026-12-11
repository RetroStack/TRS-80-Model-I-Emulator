//! What every front end says about whose work this is: the project's licence and copyright, what
//! the binaries carry that is not the project's (`NOTICE.md`), and where to report a problem.
//! Compiled in from the repository's own files, so they travel with every binary and cannot drift
//! from what the repository says.

/// The project's licence, as the repository holds it.
pub const LICENSE: &str = include_str!("../../../LICENSE");

/// What the repository and every binary carry that is not the project's work.
pub const NOTICE: &str = include_str!("../../../NOTICE.md");

/// Where a problem is reported: the repository's issues.
pub const REPORT_AT: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues");

/// How `NOTICE.md` words what every binary carries; a test keeps the two in step.
const ROM_NOTICE: &str = "Radio Shack / Tandy firmware and RetroStack's character sets";

/// The copyright lines, one per line: the project's, its licence, and the ROM inside.
pub fn copyright() -> Vec<String> {
    let copyright = LICENSE
        .lines()
        .find_map(|l| l.strip_prefix("Copyright (c) "))
        .map_or_else(|| "RetroStack".to_string(), |who| format!("© {who}"));
    vec![
        copyright,
        "Released under the MIT License".to_string(),
        format!("Includes Level II BASIC v1.3 and six character sets: {ROM_NOTICE}"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copyright line comes from the licence, and the ROM line in the words `NOTICE.md`
    /// uses, so neither can drift from the files it repeats.
    #[test]
    fn the_copyright_lines_repeat_the_licence_and_the_notice() {
        assert!(LICENSE.contains("Copyright (c) 2026 RetroStack"));
        let notice: String = NOTICE.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            notice.contains(ROM_NOTICE),
            "NOTICE.md no longer says {ROM_NOTICE:?}"
        );
        let lines = copyright();
        assert!(lines[0].starts_with("© 2026 RetroStack"), "{lines:?}");
        assert!(lines[1].contains("MIT"));
        assert!(lines[2].contains("Tandy"));
    }

    /// Problems are reported on the repository's issues.
    #[test]
    fn problems_are_reported_on_the_repositorys_issues() {
        assert!(REPORT_AT.starts_with("https://github.com/"), "{REPORT_AT}");
        assert!(REPORT_AT.ends_with("/issues"));
    }
}
