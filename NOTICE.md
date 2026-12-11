# Third-party content

The emulator's own source is MIT, in [LICENSE](LICENSE). Some of what travels with it, or
is reachable through it, is not this project's work. This says what, and whose.

## Included in this repository

**ROM images, in [`roms/`](roms/).** Full provenance and the image table are in
[`roms/README.md`](roms/README.md) — the short version:

- `roms/system/` holds eight system ROMs, one combined image each. Seven of the eight are
  Radio Shack / Tandy firmware for the TRS-80 Model I — Level I BASIC and the Level II
  builds from v1.0 to v1.3, plus a keyboard-bounce patch of v1.3 — included here so the
  emulator can run the machine it emulates.
- `diagnostic.bin` is a **community diagnostic ROM by Frank IZ8DWF, Dave KI3V and Adrian
  Black**. It is not a Radio Shack product, though two earlier versions of this project's
  documentation described it as one.
- `roms/char/` holds the six character generators, numbered as **RetroStack's
  eight-option replacement ROM** numbers them. That device is also where the system
  images were dumped from, and its layout is RetroStack's work.

## Compiled into every binary

Every desktop binary, and both phone apps, carry Level II BASIC v1.3 and the six character
generators from `roms/` compiled in, so a machine can start with no file to find. That is
Radio Shack / Tandy firmware and RetroStack's character sets, under the terms above; the other
seven system ROMs are not in any binary. The release archives carry this file for that reason.

## Not included, and reachable by name

`trs80 dos list` names several disk operating systems, and `trs80 dos fetch` downloads one
into a local directory. **None of them is redistributed by this project.** No disk image
of any operating system is in this repository or in any binary built from it; the
catalogue holds a name, a description, the hardware each expects, and the URL of an
archive that hosts it.

Their copyright and redistribution terms are their own and differ between them. This
project makes no claim about any of them — where an archive states its own terms in the
file, `dos fetch` prints that text as it found it, and it is between you and the rights
holder. Downloading something is your decision, which is why nothing here does it without
being asked.

The catalogue currently names:

| `--dos` | | Archived at |
|---|---|---|
| `ldos` | LDOS 5.3.1 (Model I), MISOSYS | tim-mann.org |
| `trsdos23` | TRSDOS 2.3, Radio Shack / Tandy | classic-computers.org.nz |
| `newdos80` | NEWDOS/80 2.0, Apparat Inc. | classic-computers.org.nz |

The Media window, opened from the desktop window's toolbar, has a RetroStore tab, which lists
the Model I games and applications in the [RetroStore](https://retrostore.org) catalogue.
**None of them is redistributed by this project either.** No title, file or picture from the
store is in this repository or in any binary built from it. Opening the tab asks the store's
public API for its catalogue, then for each title's list of files, the one file that would load
it, and its picture, so the tab can show them and say whether this machine can run each one;
those are kept in memory. A title is written to disk, into the media folder, only when its
button is pressed. Each title's terms are its own, and as with the systems above, this project
makes no claim about any of them.

The assembler's Chat tab fetches the skills of
[RetroStack/TRS-80-Model-I-Claude](https://github.com/RetroStack/TRS-80-Model-I-Claude), a plugin
under the MIT licence, copyright (c) 2026 RetroStack (Marcel Erz). **It is not redistributed by
this project either.**
- Nothing of the plugin is in this repository or in any binary built from it.
- Its skills are downloaded from GitHub, all from one commit, only when the person presses
  Download in the chat's settings, and kept in their own user folder for later runs.
- They go to the language model the person chose, as part of the conversation.

## Test images

`crates/trs80-core/tests/real_disks.rs` and `crates/trs80-disk/tests/real_images.rs` run
against real operating-system images when `TRS80_TEST_DISKS` points at a directory of
them, and skip otherwise. Nothing is downloaded and nothing is stored; those tests are
skipped in CI for the same reason this repository ships no images.
