# Changelog

One entry per piece of planned work, newest first, headed
`## <version> - <day month year> - <title>`. The revision moves for additions and fixes, the
minor version for a change that breaks something a script or an agent relies on, the major
version for a rewrite.

## 0.2.0 - 21 November 2026 - Sweep at bc72d53

A sweep of the whole repository as it stood at `bc72d53`: dead code, documentation, messages,
duplication, structure, bugs, logging, usability, inconsistencies, supportability, half-built
features and security. It is the first since the sweep at `3c66587`, and the first to cover the
Android and iOS apps, the chat, the assembler editor and the saved settings.

No feature is removed. Behaviour changes only where something was broken or half built, and each
such change is listed below under the phase it landed in.

The version is 0.2.0 because some of the fixes change what a script or an agent can observe.
`Cargo.toml` moves to 0.2.0 with the last commit of the sweep; until then a binary still reports
0.1.0.

This entry grows as each phase lands.
