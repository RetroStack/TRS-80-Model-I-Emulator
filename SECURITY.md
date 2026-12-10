# Security

## Reporting a problem

Please report a security problem privately, not in a public issue: on this repository's
**Security** tab, choose **Report a vulnerability**. The report and the discussion of it stay
between you and the maintainer until a fix is out, and you are credited in the advisory unless
you would rather not be.

Say what you found, how to reproduce it, and which version (`trs80 --version`) or commit it is
in. A proof of concept helps, but is not needed.

## Versions

Fixes go into the latest release and `main`. Older releases are not patched: the fix is to
update.

## What counts

The emulator runs untrusted things by design: disk and tape images, programs, saved states,
and whatever a language model writes. A way for any of them to reach past what the emulator
lets them is in scope. In particular:

- **The servers.** `trs80 serve` (the browser view and its `/tool` and `/upload` routes) and
  `trs80 mcp`: reaching them from another machine without the run token, reading or writing
  files outside the folder they were given, or getting around the upload limits.
- **The file tools** used by agents, the in-app chat and the browser view: a path, link or name
  that escapes the root they were given.
- **Keys.** The chat's provider keys, kept in the system keychain on the desktop, the Keystore
  on Android and the Keychain on iOS: one leaking into a log, a settings file, a request it was
  not meant for, or the Rust library, which is never meant to hold one.
- **Media and saved states.** A crafted image, tape, archive or `.state` file that crashes the
  emulator, hangs it, or writes somewhere it should not.
- **The installers and the release archives**: `scripts/install-binary.*`, the checksums, and
  the build attestations each archive carries from 0.2.0 on.

Not in scope: what an emulated program does inside the emulated machine, and anything that
needs someone to have already changed your settings file or your keychain.

[crates/trs80-http/README.md](crates/trs80-http/README.md) says what the browser view trusts,
on loopback and off it.
