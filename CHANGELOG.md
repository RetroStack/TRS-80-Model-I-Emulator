# Changelog

One entry per piece of planned work, newest first, headed
`## <version> - <day month year> - <title>`. The revision moves for additions and fixes, the
minor version for a change that breaks something a script or an agent relies on, the major
version for a rewrite.

## 0.3.3 - 19 December 2026 - A one-line status bar on the bottom edge

On the Android and iOS apps, with the bars out, a status bar on one line now sits on the phone's
bottom edge. It used to keep clear of the home indicator's strip, or Android's gesture handle, and
fill the strip with its background, so it looked twice as tall as its 32 points of content. The
desktop window, the browser view and the command line are unchanged.

The version is 0.3.3: a change to the phone apps' layout, and nothing a script or an agent relies on
changes. The workspace, both bridge crates and both apps say 0.3.3.

### The status bar
- **On one line, it reaches the bottom edge,** as on a phone on its side without the inspector.
  The screen above it gains the strip.
- **On two lines, it keeps the strip as before,** so the indicator never sits on the lamps. The bar
  takes two lines with the inspector beside the screen on an iPhone, and in narrow iPad or split
  screen windows.
- **On Android, it still keeps clear of what can be tapped:** three-button navigation along the
  bottom, a cutout, and the on-screen keyboard. Only a gesture handle is sat beside.
- **Full view is unchanged.**

### Known limits
- **The indicator or the handle crosses the bar:**
  - a message's text can pass under it;
  - on small iPhones it can touch the floppy lamp.
- **A swipe up that starts on the bar goes home.** Taps on the bar work as before.

## 0.3.2 - 12 December 2026 - One button for full view

On the Android and iOS apps, one button in the screen's top-left corner now puts the toolbar and
the status bar away together and brings them back. It replaces 0.3.1's rail: two buttons in a
column on the right. In full view, the screen and the drawn keyboard reach every edge of the phone,
and the keyboard is as wide as the phone. The desktop window, the browser view and the command line
are unchanged.

The version is 0.3.2: everything is added or changed in the phone apps, and nothing a script or an
agent relies on changes. The workspace, both bridge crates and both apps say 0.3.2.

### The button
- **One expand/collapse button,** in the screen's top-left corner in both states:
  - two arrows out to the corners while the bars show, two arrows in while they are away;
  - its words say what a tap does;
  - while a message waits in full view, it carries the dot the rail had.
- **One setting.** Full view is a single remembered flag, so Settings › Display's Collapse
  Buttons (left or right) goes.
- **The picture keeps clear of the button.** Where the picture would sit under it, as in an iPad
  upright or Android split screen with the keyboard out, the picture moves down; it is never
  shrunk. A phone on its side is untouched.

### Edge to edge
- **The grey around the picture and the keyboard's case reach the phone's edges:**
  - beside the Dynamic Island, where the window's white showed;
  - beside a camera cutout;
  - in full view, under the keyboard, where a strip was left.
- **The keys keep clear of the island or the cutout,** and in full view the bottom row sits on the
  bottom edge.
- **On iOS in full view,** the home indicator fades, and the first upward swipe from the bottom
  edge goes to the keyboard.
- **On Android in full view,** the status and navigation bars hide, and a swipe in from an edge
  shows them for a moment. They hide again after a sheet, a dialog or a menu. On Android 10 and
  before, the hidden status bar's inset is no longer left as a strip.

### Known limits
- **iPhone, full view, inspector open:** with the inspector beside the screen, the picture fills
  the height and cannot move down, so the button covers about two characters of its top rows.
- **Android, full view:** while a sheet or a dialog is open, the system bars can show and the screen
  behind them moves. It settles back when the sheet or dialog closes.

## 0.3.1 - 12 December 2026 - Room on a phone on its side

The Android and iOS apps give a phone on its side as much screen as it has. The bars fold away,
the drawn keyboard covers the screen instead of shrinking it, the editor is one row of icons, and
the inspector sits beside the screen. The game pad, and any game controller, can give any control
any key, in named profiles. The desktop window, the browser view and the command line are
unchanged.

The version is 0.3.1: everything is added, and nothing a script or an agent relies on changes.
The workspace, both bridge crates and both apps say 0.3.1.

### The screen

- **Fold the bars away.** The rail beside the screen folds the toolbar and the status bar away and
  brings them back. Its side is set in Settings › Display, right by default.
  - While the status bar is away, its message and Undo show over the top of the screen, and a dot
    on the rail says one is waiting.
  - Both apps remember what is folded.
- **A shorter status bar:** about 32 tall, from 56 dp on Android and 52 pt on iOS, and on one line
  on every phone on its side. Its lamps' touch areas are their boxes, 40 by 28 dp and 44 by 28 pt;
  each lamp's action is also in Settings or the inspector.
- **A grey surround** about the picture, so its edges show against the black screen. It is a theme
  role in Rust, held to 3:1 against black in light and dark.

### The drawn keyboard

- **It covers the bottom of the screen** instead of taking a share of the height. The picture moves
  up where there is room, and stays its full size.
- **When it covers the row the cursor is on,** that row is drawn just above it. The cursor comes
  from the ROM's 4020 through a new bridge call, `trs80_cursor` / `nativeCursor`.
- **Keyboard Transparency:** opaque by default, up to 50% see-through, in Settings › Display. The
  range is Rust's.
- **The pad hides while it is out,** and lets go of what it held.

### The game pad, game controllers and profiles

- **Up to six buttons** over the screen, never more than two high, each with a label of its own,
  added, removed and named in Settings › Controls. A label that was only the old key's name follows
  a new key.
- **Any control of a game controller can be given any key:** the D-pad, A, B, X, Y, the shoulders,
  the triggers, both sticks pressed and leant, Menu and Options.
  - Each control is bound to "same as the pad" (what it always did), nothing, or a key.
  - Rust decides all of it, the dead zone and the trigger's press and release included. The apps
    send each control and each axis as they come. Android keeps every gamepad button from falling
    through to Back.
- **Named profiles** of the stick, the buttons, their labels, the diagonals and the controller.
  - Each is saved as it is edited, and made, switched, renamed and deleted in Settings › Controls.
  - A pad from 0.3.0 becomes the profile "Default".
- **The key picker on iOS** gains Android's search field and the tick on the key in use. It also
  opened empty before, which is fixed.
- **A saved pad that had to be put right now says so.** It was repaired twice, and the notes were
  thrown away.

### The editor

- **One row of icons:** the origin, Compile, Load, Compile & Run, the files menu, Save, and the
  debugger's five. Six new drawn icons, the same on both phones. Each is named by its tooltip and
  to a screen reader.
- **New, Save as and the sources** are one menu, behind the folder.
- **Android's "Assembler"** moves into the handle row beside the X.

### Media, Storage and the Debugger

- **The inspector sits beside the screen** wherever the picture keeps at least 85% of its size: every
  phone on its side, and every tablet. It is a sheet on a phone upright. On an iPhone on its side
  it had covered the whole screen.
- **One header row:** the switcher, the pane's name and the X.
- **Compact panes:**
  - folds 32 tall;
  - chips for Write Back and Speaker;
  - drives, decks and files on one line with small buttons;
  - the debugger's controls as icons, with the stop condition beside them;
  - address fields in their folds' headers;
  - a dump of 8 or 16 bytes a row, whichever fits;
  - the disassembly and the dump side by side where the pane is wide.

## 0.3.0 - 11 December 2026 - Lectern-style window and apps

The desktop window and both phone apps reworked after the design of Lectern, a macOS app: one
look, a menu bar, an inspector beside the screen, a Settings window and an About panel. The
browser view and the command line stay as they are.

No feature is removed. Every control keeps a home: `trs80-gui`'s README lists where each of the
window's went, and each phone's README where its sheets went.

The version is 0.3.0, because the window's keys and where its controls live change what a person
relies on. The workspace, both bridge crates and both apps say 0.3.0, which is what the release
workflow checks a `v0.3.0` tag against.

### L1 — desktop foundations

- **The window's look is Lectern's:**
  - colour roles for light and dark: the window, a group, a control, a field, a floating window,
    hairlines, text, secondary text, the accent, warnings and failures;
  - a type scale with body text at 13 points and captions at 10;
  - the spacing of a native form, and rounded controls, at a radius that leaves a checkbox
    square rather than as round as a radio button;
  - the system blue as the one accent.

  Every text role reads at 4.5:1 or better on every surface it sits on, in both themes, and the
  test that held the old roles holds the new ones. The lamps and the register pills are measured
  on the new fills, and still clear their floors.
- **On a Mac the window draws in the system's fonts:** SF Pro for text, Menlo for code, and a
  bold face for headings. Each file is checked before egui is handed it, and any that cannot be
  read, and every other system, keeps egui's own. The toolbar's captions are measured in both.
- **A form kit for Settings and the inspector:**
  - sections with a heading and a footnote, rows with an "i";
  - switches and segmented controls;
  - foldable sections whose summary shows while folded;
  - tiles, and rows that keep a tile's options beside it.

  Each piece is read out by a screen reader under its role and name. In the machine's window
  Tab reaches none of them, so the machine keeps the keys.
- **Eleven new drawn icons,** for what comes next: the sidebar switch, the "i", the Settings
  tabs (sliders, the computer, a character glyph, a monitor, a keyboard, a speech bubble, a
  magnifier) and the Storage and Program panes.
- **`window.toml`, the window's own memory,** kept in your own folder rather than beside
  `trs80.toml`: whether the sidebar shows, its pane, its width and its folded sections. A key
  it does not know is passed over, a broken file is said once and read as the defaults, and it
  is written whole or not at all. `trs80.toml` is not touched.

### L2 — commands, menus and About

- **One table of the window's commands.** Every command has one name, one menu, one place and
  one shortcut per system. The toolbar, the keys, the tooltips, the Input tab's list and the
  menus all read it. Tests hold its rules:
  - titles in Title Case, and "…" only on a command that asks something first;
  - no key used twice in a window, and no Ctrl+Alt, which is AltGr on many keyboards;
  - the text-editing keys belong to the Edit menu alone;
  - every function key the window keeps is a command's, and no command's key reaches the
    machine.
- **Settings also opens with ⌘, (Ctrl+, elsewhere),** beside F10. A function key held with Cmd
  or Ctrl no longer runs its command, as a shortcut never did.
- **Menus.** On a Mac they are in the system's own menu bar:
  - TRS-80, with About, Settings…, Services, Hide and Quit;
  - File, Edit, Machine (the speeds in a Speed submenu), Debug, Build, View, Window and Help.

  Quit asks about unsaved source, as closing the window does. On Windows and Linux the same
  menus are a band above the toolbar. A greyed item says why in its tooltip there; a ticked one
  shows the speed and the windows that are open.
- **Esc that closes a menu no longer also sends BREAK** to the machine.
- **The Edit menu works in every text field, and on the machine.** Undo, Redo, Cut, Copy, Paste
  and Select All reach the field that has the keyboard, in any window. With the machine in
  front, Paste types into it, and Copy, which reads Copy Screen Text then, copies the screen's
  text. Ctrl+C does that too where there is no menu bar.
- **The menus act for the window in front.**
  - There is one Open… ⌘O, the Assembler's included, which sends a source to the Assembler and
    anything else to the machine.
  - Save Source, Save Source As… and the Build menu act while the Assembler is in front.
  - Close Window ⌘W closes the Assembler or Settings.
- **About and Help.**
  - About TRS-80 shows the build (version, commit, features, system and processor), the
    copyright and licence lines, the ROM notice and where to report a problem. It is the
    system's own panel on a Mac and a small window elsewhere.
  - Help holds Keyboard Reference ⌘/, which opens Settings on the Input tab, Copy Diagnostics
    (moved here from the General tab, with the rest of its About group), Report a Problem, and
    Licences, which shows LICENSE and NOTICE.md.

### L3 — the inspector

- **A sidebar beside the screen,** on the right of the main window, holding one pane at a time:
  Media, Storage, Program and Debugger. A row of icons at its top picks the pane; each icon's
  tooltip names it and says what it holds.
  - Its width is dragged from 300 to 560 points.
  - Whether it shows, its pane, its width and which of its sections are folded are kept in
    `window.toml` in your own folder, never in `trs80.toml`.
  - Showing it widens the window by its width, so the picture keeps its scale, and hiding it
    gives that back. It does not widen a maximised or full-screen window, or one that would no
    longer fit its monitor.
  - On a first launch it starts hidden where the picture would be smaller beside it.
- **The floating windows and two Settings tabs become panes:**
  - the Media library window becomes the Media pane, on ⌘1 and F8;
  - Settings' Storage tab becomes the Storage pane, on ⌘2;
  - Settings' Program tab becomes the Program pane, on ⌘3;
  - the Debugger window becomes the Debugger pane, on ⌘4 and F9.

  Each pane's key shows that pane, or hides the sidebar if it is already showing, as F8 and F9
  toggled their windows. Settings now holds only what rebuilds the machine.
- **On the toolbar, a Sidebar toggle, last, replaces the Media and Debug buttons.** The View
  menu has Show Sidebar / Hide Sidebar (⌃⌘S, Ctrl+Shift+I elsewhere) and the four panes, each
  ticked while it shows.
- **The lamps for the floppy, the cassette, the sound, the printer and the RS-232 card open the
  Storage pane.** The clock and the lowercase mod still open Settings' Machine tab.
- **Each pane is built of sections that fold to one line saying what they hold,** such as
  "Drive 0 — LDOS.dsk, modified", kept folded from one launch to the next. A section stays open
  while something in it needs looking at: a disk with unwritten changes, a Discard waiting for
  its answer, an armed recording.
  - Media: the Folder and RetroStore parts, and in the Folder part "In the machine" and the
    library, each file on two lines with its button.
  - Storage: Write back and Speaker as tiles, then Drives, Cassette, Printer and RS-232. Write
    back was "Write all disks back", and Speaker the speaker checkbox.
  - Program: loading a program, running from an address, and the saved states, with Save State
    and Load State as tiles beside the slot.
  - Debugger: registers, the listing, breakpoints and memory, in rows of 16 bytes where the pane
    is wide enough and 8 where it is not.
  - Media and Storage end with a link to the Settings tab that changes what they work with.
- **The keyboard stays with the machine.** Every control in the sidebar but a text field is
  clicked and never focused, and in the main window Tab no longer moves the keyboard at all
  until a field has been clicked into. One press parked it on the sidebar's first button, and
  the Space bar then pressed that button instead of reaching BASIC.
- **On a Mac the main window has a unified title bar:** the toolbar's colour runs under the
  traffic lights and the title. Dragging there moves the window and a double-click zooms it.

### L4 — the Settings window

- **Settings is a window of its own, 660 points wide and the same height on every tab,
  titled with the tab it shows.**
  - On a Mac it runs under a unified title bar, as the main window does.
  - A strip of icon tiles picks the tab: General, Display, Input and Chat, then Machine and
    Video, then Search.
  - Under the strip a line says where the tab's settings act: at once, or at Apply and
    Restart.
  - Each tab is grouped rows, as Lectern's are: a title and an ⓘ on the left, the control on
    the right, toggles as switches named by their rows, and a footer under a box where one
    explains it.
- **It opens on General,** or on the tab and part where changes are waiting. The lamps, the pane
  links, "Chat Settings…" and Keyboard Reference open their own tab and part. ⌘,, F10, the gear
  and Settings… in the menu all open it.
- **Machine is in three parts: Model, Expansion and Drives.** Video is in three: ROMs, Characters
  and Options. A segmented switch under the scope line picks the part.
- **A change waiting for Apply is marked where it was made:** a dot before its row, a dot on its
  part, and on its tab the count badge the toolbar's Settings wears. Apply, Revert and the
  change list are on Machine and Video, where the changes are; the other tabs keep the status
  line.
- **General:** When the Window Closes, Folders and Saved Settings.
- **Display:** Scanline Gaps, Green Phosphor, Crisp Scaling and what the machine is showing.
  - Full screen is in the View menu and on the toolbar. Entering it closes Settings first, from
    every route.
  - The screenshot is in the File menu and on the toolbar.
- **Input:** Key Mode, Positional or Symbolic. Then every key the window answers to, built from
  the command table and the keymap, so F10 shows as Settings' second key and F8 and F9 as the
  panes'.
- **Chat:** the provider, its key or Ollama's address, the model, Save, Forget Key and the
  skills, moved from behind the assembler's gear. That gear is a "Chat Settings…" link.
  - An unsaved form stays while Settings is open and goes when it closes.
  - Closing Settings with a key typed and not saved asks first, on the Chat tab.
- **Search finds any row by its name or what its ⓘ says,** and shows its page with the row lit.
  Cmd+F (Ctrl+F on Windows and Linux) inside Settings goes there; nothing found reads "No
  settings match.".
- **What was "Setup" in the code is "Settings" throughout,** as it was on screen since the sweep.
- **A test holds every control from before the rework to a home** in a tab, a pane, a menu or the
  toolbar, by its name or that of what took its place.

### L5 — Android

- **Lectern's colours, type and corners.** The window's eleven colour roles move from the desktop
  to `trs80_host::palette`, one source for all three apps. Their contrast test moves with them:
  every text role clears 4.5:1 on every surface, in both themes. The phones' theme readout
  serves them, and Android's Material colour scheme, type scale (13, 12, 10 and 26) and corners
  (6, 8 and 10) are built from them.
- **Settings replaces the setup sheet:** General, Machine, Display, Controls, Chat and About.
  - On a phone, a list of pages, and a page with a way back. From 720 dp wide, the list beside
    the page.
  - Each page says where its settings act: at once, at Save, or at Apply and Restart.
  - Rows have an ⓘ that opens a rich tooltip, switches named by their rows, and groups in a box a
    step off the window.
  - Machine is in three parts (Model, Expansion, Drives), with a dot on each change and on its
    part, and Apply and Revert under them.
  - Controls is the game pad's settings. The Pad sheet is gone.
  - Closing Settings asks first about machine changes not applied or a chat key not saved, and so
    does leaving the Machine page with changes.
- **The chat's settings run on the desktop's controller.** New bridge calls put Android on
  `trs80_chat::form::Settings`, and its own port of the flow goes (C7.06's phone half). Android
  gains the desktop's Ollama confirmation. The shared hint no longer carries the desktop's
  keyboard sentence. The editor's gear opens Settings › Chat, and the editor comes back after.
- **About:** the icon, the name and the build; the engine's and the device's lines; the copyright
  lines; Licences; Copy Diagnostics; Report a Problem. The licence, the notice, the copyright
  lines and where to report move to `trs80_host::notice`, which the desktop uses too, and the
  phones' readouts serve them.
- **The inspector** replaces the Media and Debugger sheets. Its panes are Media, Storage and the
  Debugger, behind an icon switcher. It is a column beside the screen from 1000 dp wide, and a
  half-height sheet on a phone. Sections fold, and Storage opens with Write Back and Speaker
  tiles. The floppy and cassette lamps open Storage.
- **The More menu is always on the bar,** grouped as the desktop's menus (File, Machine, View,
  Help), with ticks, keys and the "…" rule.
  - One command table drives it, the hardware keyboard's Ctrl and function keys, Keyboard
    Reference (Ctrl+/) and the system's shortcut list.
  - A test holds every command the desktop also has to the desktop's key.
- **Looked at on an API 29 emulator,** at tablet and phone widths: every Settings page, the
  inspector's three panes, and the More menu.

### L6 — iOS

- **Lectern's colours.** The window's roles from `trs80_host::palette` become SwiftUI colours that
  follow the system's appearance.
  - The app is tinted with Lectern's accent, and the toolbar is the window's colour.
  - Whatever says something failed is drawn in the error role, not the system red.
  - Type stays as text styles, so Dynamic Type still applies.
- **The chat's settings run on the desktop's controller,** through new FFI calls, as Android's do.
  - iOS's own port of the flow goes, with the two FFI calls it used.
  - iOS gains the desktop's Ollama confirmation.
- **Settings replaces the setup sheet:** General, Machine, Display, Controls, Chat and About, in
  grouped forms.
  - Two columns where there is room (a phone on its side, and an iPad's page-sized sheet), and
    otherwise a list with the page pushed onto it.
  - Every row's ⓘ is a popover, a popover on an iPhone too.
  - Machine is in the desktop's three parts, with marks, Apply and Revert. A machine without an
    Expansion Interface no longer opens with its part marked as changed.
  - A lamp opens Machine at its part and row. Pad opens Controls at half height, with the pad
    still answering. The chat's gear opens Chat over the editor.
- **About:** the icon, the name and the build; Licences; Copy Diagnostics; Report a Problem; the
  copyright lines at its foot.
- **The inspector** replaces the Media and Debugger sheets, through SwiftUI's `.inspector`.
  - A column beside the screen on an iPad, and a sheet on an iPhone.
  - Its panes are Media, Storage (with Write Back and Speaker tiles) and the Debugger, with
    folding sections.
  - The toolbar now measures the width it is offered, so it folds into More beside the column. It
    claimed its widest layout's width once laid out, which Split View would also have shown.
- **One command table:**
  - it drives the menu bar on an iPad (`.commands`), More (now always on the bar and grouped),
    the hardware keyboard and Keyboard Reference;
  - the keys are the desktop's macOS ones, held to `menus.snapshot` by a test.
  - The function keys stay on the key catcher's presses rather than `UIKeyCommand`, which repeats
    while a key is held.
- **The bridge's old chat check and list calls go.** Their test now runs through the controller.
- **Looked at in the simulator** on an iPhone 17 Pro held sideways and an iPad Pro 11-inch: every
  Settings page, the ⓘ popover, the marks and the discard question, About and Licences, the
  inspector as a sheet and as a column, and More.

### L7 — close

- **One name for each thing, on every front end.** A test reads what the desktop's menus, tabs
  and panes, Android's string resources and iOS's string catalogue say.
  - It holds 45 names to all three, ignoring case.
  - It holds seven retired names to none: Setup, Preferences, Continue, Keyboard Shortcuts,
    Licenses, Green Screen and Scanlines.
  - It found both phones' ⓘ for Green Phosphor beginning "A green screen". It now reads as the
    desktop's does.
- **The READMEs:**
  - the root README describes the window: menus, toolbar, sidebar and Settings, and the keys;
  - `trs80-gui`'s has both platforms' keys, every part of the window, and the table of where each
    old control went;
  - each phone's has a "Where things are" section and the table of where its sheets went.
- **0.3.0** everywhere the release check looks, and in the three lockfiles' trs80 crates.

### Left for later

- **UI-71's other half,** an iPad and Android tablet layout with the source and the screen side
  by side. The sweep moved it to this rework, but the rework's plan never took it up: the phones'
  assembler keeps its Screen tab. It waits for the owner to decide whether it is wanted.
- **The phones' build numbers** (`versionCode`, `CURRENT_PROJECT_VERSION`) are still 1. A store
  needs each upload's to be higher than the last.
- **Not confirmed from this Mac:**
  - the in-window menu bar on Windows and Linux, which CI builds and tests but no one has looked
    at;
  - both phone apps on real devices rather than an emulator and a simulator.

## 0.2.0 - 21 November 2026 - Sweep at bc72d53

A sweep of the whole repository as it stood at `bc72d53`: dead code, documentation, messages,
duplication, structure, bugs, logging, usability, inconsistencies, supportability, half-built
features and security. It is the first since the sweep at `3c66587`, and the first to cover the
Android and iOS apps, the chat, the assembler editor and the saved settings.

No feature is removed. Behaviour changes only where something was broken or half built, and each
such change is listed below under the phase it landed in.

The version is 0.2.0 because some of the fixes change what a script or an agent can observe.
The workspace, both bridge crates and both apps say 0.2.0, which is what the release workflow
checks a `v0.2.0` tag against.

### Phase 0 — foundations

Nothing here changes what the emulator does. It makes the checks honest before anything else is
changed.

- **CI can pass again.** The Intel Mac job named `macos-13`, an image GitHub has retired, so it
  never started; it runs on `macos-15-intel`, and so does the Intel release build, without which
  no release could be published. Four tests failed on Windows: the file tool's sandbox now
  refuses any rooted path there, including `/etc/passwd` and `C:name`, which `is_absolute()`
  let through to a later check; one test escapes a Windows path inside JSON; one that relied on
  an empty `PATH` is not built on Windows, where that hides nothing. Eight doc links that
  rustdoc refused are fixed.
- **The two mobile bridge crates are in CI.** They are workspaces of their own, so nothing on
  GitHub had compiled them. A new job formats, lints, tests and documents each, and the audit
  covers all three lockfiles. Every build of a bridge passes `--locked`. Both test scripts take
  `--strict` (and honour `CI`), so a missing toolchain is a failure rather than a pass with a
  note. A successful Gradle build prints its Rust warnings, the bridges build with the root's
  development profiles, and `./gradlew assemble` puts release Rust in the release APK.
- **Tests that could not fail now can.** The snapshot golden writes the drive-select latch it
  described; the HTTP echo test parses the reply instead of looking for text no reply contains;
  the glyph scanner follows a string across lines and through raw strings, has a test of its
  own, and reads every source file of the three crates the window draws from, with a test that
  fails when a file is missing from its list.
- **Two conventions written down,** in a new `CONTRIBUTING.md`: how messages are worded and
  where the tests that pin them are, and where a module and its tests go. Five exceptions to
  the second were moved, with no change to any test.
- rustdoc also checks links on private items, in the workspace and both bridges; four were dead.

### Phase 1 — enabling restructures

Mostly mechanical, to make later phases cheaper. Two additions are labelled below.

- **The phones share one crate.** The half of each phone bridge that decides what the app does
  (the emulator object, the keyboard, the game pad, the lamps, the screen, the audio ring and the
  editor's colouring) was two copies, about 5,500 lines each, kept in step by hand. It is now
  `crates/trs80-mobile`, a member of the root workspace, so `cargo test` and CI test it. The
  bridges re-export it and keep only their boundary code. Both test scripts run it, and both
  READMEs show where it is.
- **The window's crate publishes only `run`.** `trs80-gui`'s modules and `App` are private, so
  the compiler can see dead code in it. `App`'s members carry `pub(crate)` exactly when another
  file uses them. `trs80-chat`'s internal modules are crate-private too.
- **Feature: a character generator from a file.** Setup's Video tab offers "From file…" for
  both generators. The model could already hold such a source and the settings file could name
  one, but nothing could choose it. A generator named that way used to restart with the old
  glyphs and no error. The file is now read and size-checked, and a wrong one is refused by
  name.
- **The window's tests share one kit:** one way to build a window over a real machine, one
  scratch folder, one status reader and one walk of the accessibility tree, in place of eight,
  three, two and six copies.
- **One `png`, and lockfiles that agree.** The workspace moves to `png` 0.18, the version
  `image` uses, so the root build stops compiling two copies. Both bridges' lockfiles are pinned
  to the versions the root workspace is tested with. A new `scripts/check-lockfiles.sh`, run by
  CI, fails when they drift. Each bridge now depends only on what it calls itself.
- **Feature: `TRS80_LOG`.** Set it and every MCP request, browser-view request, download or web
  API call and serial connection is named on stderr, with its status and time. stdout is
  untouched, and no header, body, key, query string, password or control character a peer sent
  reaches the log.
- **The phone apps log.** Every failure an app shows is also a warning in logcat (tag `trs80`)
  or the unified log (subsystem `org.retrostack.trs80`), on Android with the exception that
  caused it. `adb shell setprop log.tag.trs80 DEBUG` also raises the Rust side's level there,
  and a Rust panic names its thread.

### Phase 2 — high priority

Every item ranked high in any dimension, most severe first, each bug fix test-first. Behaviour
changes here are fixes of what was broken or the completion of what was half built.

**Security**

- **Writes never follow a planted link.** Every file the program writes, the settings file and
  disk write-back included, goes through one link-safe replace: a new file renamed into place.
  The media library's "never replace" placing has its own fresh-file helper.
- **The agent's saves** replace a file whole (a hard-linked twin is left alone), say
  `replaced` rather than `wrote` when a file was there, and refuse a hidden name. Overwriting
  itself stays, because the chat and the RetroStack skills rely on it.
- **The browser view decides who is local by the peer's address,** not the `Host` header a
  client sends; `Host` must still name loopback, which is the DNS-rebinding defence.
- **The chat asks before sending anything to an Ollama off this machine** whose address came
  from a settings file: the settings open on that address, naming the host, and nothing is sent
  until Save. A confirmed address is remembered in the user's own folder.
- **The chat's files stay in a real folder** inside the media folder (a link is refused), and
  without a media folder in the user's own folder rather than the shared temporary directory.
- **Adding a file to a phone's library never replaces or deletes one:** a different file of
  the same name goes in as "name (2)", and the same file is used as it is.

**Lost work and wrong results**

- **Disks:** a saved disk takes the identity of what it holds, so a state file saved after a
  write-back keeps later writes; a DMK track with no address marks keeps its length across
  saves (it doubled each time, then failed); a JV3 disk of more than 2,901 sectors is written
  as the two blocks it is read as; putting a disk in over a modified one writes the old one back
  first, or refuses; Write Track formats a whole track at the density written, on a cylinder or
  side the image lacks, and the disk grows to it.
- **The machine:** maskable interrupts are taken between instructions, as on the chip, not only
  between 29,568-cycle slices. No timing test needed a new baseline.
- **The assembler:** a forward-referenced `EQU` assembles with its real value, and a symbol whose
  value changes between passes is an error; errors carry the token they are about, so the caret
  no longer depends on the message's wording.
- **The host:** pausing ends a run in progress (it used to creep on at full CPU) and the end of a
  turbo run keeps a speed chosen meanwhile; the recorder's Stop ends the take, so a later save
  writes only what was recorded; printer output is kept in a host transcript that other events
  cannot push out, and lost events are counted (`events dropped N` in the agent's reply).
- **The CLI:** every session ends through one path, so `trs80 serve` (now on Ctrl-C or SIGTERM,
  through the one new dependency, `ctrlc`), `asm --run`, `basic run`, `mcp --gui` and a failed
  `run` keep what `--save-disks`, `--record` and `--serial-log` ask; a disk no longer resets the
  machine's doubler; unticking the window's write-back is honoured at exit; status lines go to
  stderr when stdout carries data; a stale ROM path or bad value in a found `trs80.toml` is
  reported and passed over instead of stopping a bare `trs80`.
- **The agent:** hex with a non-ASCII character is refused instead of panicking; `call` with
  `sp` puts the machine's own SP back; the editor's Run wakes a halted processor; an address
  above FFFF is refused everywhere, in one wording, rather than wrapping.
- **The browser view** runs again (its script declared `send` twice, a SyntaxError), "Load and
  start" starts the program, and uploads are offered over an empty media list.
- **The desktop window:** Open… and quitting ask before replacing unsaved assembler source, and
  Cmd-Q keeps it to come back; a restart forgets disks and tapes it did not put back; keys held
  when focus leaves are let go; deck 1 is offered only with an Expansion Interface; a failed
  "Save settings now" says so; unknown settings values are reported.
- **The phones:** a saved machine the build refuses no longer crashes either app at launch (on
  iOS a double free); "Load and start" jumps to the program and returns at once instead of
  running ten emulated seconds at turbo; the Expansion Interface switch makes a machine the core
  accepts; the game pad is kept across a rebuild and a relaunch; Apply and presets write disks
  back and put disks and tapes back in (the restart plan moved from the window into
  `trs80-host`); a failure shows inside the sheet it happened in; program loads show the reply,
  not the agent's header; the library asks the host what a file is (a `.z80` was unusable, a
  `.bas` said "Load and start"); Android opens a handed-over file once rather than on every
  recreation, and names a picked file after the file, not its document id; an address typed
  into the iOS debugger cannot crash the app.

**Gaps filled**

- **`trs80 --version`** names the commit (from `TRS80_BUILD_COMMIT`, set by CI and the release
  builds), the features and the target; the MCP serverInfo carries the commit as semver build
  metadata.
- **The desktop window shows what the printer printed,** on the Storage tab, with Save… and
  Clear; the printer lamp opens it and counts the bytes.
- **New and Save as in the assemblers:** New on the desktop; New, Save as and an Origin field on
  both phones, which also ask for a name rather than overwrite `src/program.asm`. The phones take
  the default origin and the template from Rust.
- **Asking before throwing work away:** disk Discard, and the chat's Clear (which says that Undo
  AI edit goes with it) and Forget key, on every surface.
- **Load guidance from the tape itself:** CLOAD for a BASIC tape, SYSTEM and its name for machine
  code, on the desktop, the browser view, both phones and in the agent's reply; F5 is offered
  for a disk in drive 0 only.
- **The phones fit a phone:** the toolbar gives the speed slider way to a menu, then moves the
  least-used actions into More, dropping nothing; the drawn keyboard's caps are sized from the
  height there is, and whether it is out is remembered (a phone on its side starts with it
  away).
- **Files leave the Android app:** Share, Export… and Delete on library rows, through a
  FileProvider over the app's own folders, and Shot hands the picture to an app on both phones.

**Documentation that said something false**

- The MCP `trs80_file` schema shows kind `media` and every typed key a reply carries (the
  schema budget test moves from 6,350 to 6,600 characters, deliberately); the agent guide lists
  every word the header can carry; the README's commands parse (a new test feeds them all
  through the parser), it says when disk writes reach the file and when they are dropped, it
  names the phone apps and their bridges, and the ROM READMEs say CLOAD hangs on Level II v1.0
  to v1.2.

**Not done as the cards had it**

- The audit's "refuse every existing target without `force`" for agent saves (SEC-04): overwriting
  stays, and is now reported (decision 3).
- UI-02's question before a mobile preset or Apply: with write-back and remounting in place, there
  is nothing left that a question could save.
- UI-30's "Replace" choice when re-adding a file to a phone's library: keeping both is the only
  answer that cannot lose a write.
- The plan's re-baselining of timing tests after the interrupt fix (BUG-18): none was needed.
- Keeping Undo AI edit across Clear (UI-18) would change the chat's behaviour; the question says
  it goes instead.
- `--version`'s string is not yet passed to the window; the About group (SUP-13, Phase 4) will
  take it.
- The JVM tests build their media table directly, because `org.json` is a stub there; parsing
  is covered on iOS.

**To check on a device:** the toolbar and keyboard on a phone on its side and upright; the
keyboard toggle surviving a relaunch; Share, Export and Delete, and Shot's share sheet; a file
opened from Files surviving a font-size change on Android; Apply over a written disk.

### Phase 3 — correctness and hardening

The medium-priority bugs and hardening, each bug fix test-first. Behaviour changes here are fixes
of what was broken.

**The machine and its codecs**

- **Snapshots** that do not hang together (a register file, a drive, a queue out of range) are
  refused rather than run into a panic or a hang, and a snapshot only restores onto a machine
  with the same doubler, drives and printer.
- **The core:** a reset lets go of keys still being typed, and a restore keeps the watchpoints
  set before it; swapping a disk leaves the head where it was; Read and Write Sector find only a
  sector on the track the register names, as the FD1771 does; a drive not on the cable, or
  empty, sends no index pulses and no track-zero; a tape pulse holds the cassette latch while it
  is on the wire, so CLOAD works on Level II v1.0 to v1.2, from a `.CAS` too, and its pinned
  failing test now passes; the 32-column screen reads once per character.
- **The assembler:** local labels scope from the top in pass two; a bare `JR` and an operand an
  instruction does not take are refused, not dropped; a division or alignment by a symbol
  defined further down works; errors after an `INCLUDE` name the right line and the file.
- **BASIC** skips a byte-order mark and refuses characters the machine lacks rather than storing
  them as tokens.
- **Disks and tapes:** a mixed-density track reads back from JV3 without false CRC errors, and
  DMK refuses one it would garble; the JV3 writer refuses a sector its directory would move; the
  WAV chunk walk cannot wrap on a 32-bit phone, and tapes are parsed as the ROM reads them (a new
  CI job runs the tape and disk tests on 32-bit); loaders refuse a file too large to be what it
  claims before reading it.

**The host, the CLI and the agent**

- **Files:** a disk write-back keeps the image's permissions and is synced to disk; a settings
  path that is not UTF-8 is an error, not a panic; downloads write only into private files of
  their own, and curl ignores `~/.curlrc`; why a file cannot load is said one way everywhere.
- **Runs:** a breakpoint inside an agent `call` no longer leaves the machine parked; every run
  stops on an armed watchpoint, and a hit is never left over for a later one.
- **The CLI:** a typed ROM or character-set flag beats the saved pair; `asm --run` and `basic
  run` read `--config`; a relative `--load` means the working directory for every kind;
  `--lowercase`, `--printer` and `--ei` can be said either way; disk images are written through
  the host's helpers.
- **The agent:** an `INCLUDE` cannot follow a link out of the file root; `trs80_key` says when
  its wait ran out; a disassembly decodes its last instruction whole, and saved assembly
  reassembles above 9FFFh; a machine with no floppy controller refuses a disk; `call` takes the
  tighter of `ms` and `timeout_ms`; step over runs an LDIR-family instruction whole, as the
  window's does, and `RST 08h` comes back after its inline byte.
- **MCP** answers every line it cannot read, and refuses what JSON-RPC calls invalid.

**The browser view and the chat**

- **The HTTP server** caps its connections, bounds a request head and a refused request's body
  by a deadline, and survives a panic or a failed spawn; a failed upload leaves no file, the
  upload budget holds under parallel uploads, an upload needs a real length (411), and a reused
  upload folder carries on numbering. 400, 409 and 411 have their own reason phrases.
- **The page** keeps an error on screen until the next message, and a failed request never
  leaves a control stuck.
- **The chat:** Stop and Clear end the machine call under way and skip the queued ones, and one
  reply's calls are capped at 32; Ollama's models are asked about six at a time and at most 200,
  saying so when cut; a reply is read by the provider it was asked of; the editor's replace works
  in a CRLF source; a failed tool call is marked as one to every provider; a key that could not
  be had is said as that, not "No answer came".

**The desktop window**

- Library "Load and start" starts only from the program's own entry; a bare file name loads from
  the working folder; quitting saves the speed chosen, not a pause, a stop or a turbo run; "as
  started" is the character set it started with; the window keeps `--record` and
  `--serial-log` on its way out; every address field reads hex one way, a cleared field stays
  cleared, and Origin says what it read; the chat's Save keeps the provider and model in the
  settings file at once; Setup's change list numbers the drives and names every card a new
  interface brings; a long status message leaves the lamps on the window; positional mode can
  type `@`, and Cmd and Ctrl shortcuts stay off the machine.

**The phones**

- **Sound:** the audio thread pulls from a port of its own, which a machine rebuild leaves in
  place (two threads shared the machine); Android's pull reuses one buffer and plays silence
  for a closed port; after an interruption, a new output or a media reset the sound comes back,
  or switches off and says so, on both phones.
- **State:** the Write button follows the floppy lamp; an open sheet stays current; opening
  another document drops the chat's undo; going to the background or loading a state lets go of
  every key, the pad and the SHIFT latch; a machine saved under an earlier version still starts,
  filled in from the default, and says so once.
- **Bindings:** both take their numbers and dispatch from one `abi` module in the mobile crate;
  a key code past the matrix and an unknown chat action are refused on both; an empty store
  answer is an answer; every JNI entry catches a panic, and Android's release build unwinds, so
  a panic shows a sentence instead of taking the app down; both keep the panic's thread, place
  and message for the log (`trs80_panic_detail` on iOS).
- **Android:** only a tape, disk or program handed over by another app as a `content:` address
  is opened; a font size, language or other setting change no longer restarts the machine, and
  unsaved source survives the app being killed in the background; the debugger follows a Step
  and a running machine; backups carry `src/` and the settings.
- **iOS:** Setup offers Apply only when something changed; a call that answers nothing shows why
  it failed, and a reason nobody read no longer turns up later.
- **CI:** workflow tokens are read-only except where a release is published, and no checkout
  keeps the token.

**Not done as the cards had it**

- Following a symlinked disk image on write-back (BUG-25): a link planted in a downloaded folder
  could redirect it (decision 6). The fsync half is done.
- Refusing a disk for an absent drive is C8.14's (BUG-92); here an absent drive only stops
  sending index pulses.
- A per-peer connection limit, or slots kept for loopback, in the HTTP server: a held connection
  now costs its holder a reconnect every ten seconds, which the cap absorbs.
- Key codes past the matrix are refused on both phones, not clamped as the card said: Android cut
  them down and iOS clamped them, and both pressed a key nobody asked for.
- A saved machine from an earlier version takes array fields such as the drives whole from what
  was saved, not merged entry by entry.
- The desktop chat's Save writes the `[chat]` table to the settings file at once (INC-27 left the
  choice open).
- SUP-45's abort message and last-crash file: a panic no longer kills the Android app.
- STR-06's `with(fallback, body)` around every iOS call: the one-line `guard let h = handle` is
  Swift's own form of it, and the handle's type change removed the conversions that made it
  noisy. iOS keeps a specific fallback sentence at each site rather than Android's one.
- The panic's own text stays out of `trs80_last_error`, which keeps the one sentence a person can
  act on; it is in `trs80_panic_detail` and the log.
- The audio port was not run under ThreadSanitizer, which needs a nightly toolchain.
- actionlint and zizmor were not available to check the workflow change; the Windows, Linux and
  32-bit jobs, and the token change, are confirmed only by a CI run.

**To check on a device:** sound after headphones go in and out and after a call, on both phones;
a font-size change on Android with a typed BASIC program, which stays; unsaved source after
`adb shell am kill` in the background; the Android debugger following Step and Run; an `am
start` of a `file:` address refused; a forced panic in an Android release build leaving the app
running; the iOS Setup button saying "No changes" when nothing changed; a backup and restore
bringing back `src/`.

**For the owner:** set the repository's default workflow token to read-only (Settings, Actions,
General).

### Phase 4 — finishing half-built features

Features that existed in part, finished. Nothing is removed; where a card offered "retire it",
the feature was built instead.

**The machine and its codecs**

- **/CMD files:** comment records (a title, a copyright block, a patch name) are passed over by
  their length, as DOS loaders do, instead of refusing the file.
- **Level I tapes:** framed as the Level I ROM writes and reads them, so a Level I machine CLOADs
  a tape and the tape tools name the format; a `.cas` in a Level I machine's deck plays at its
  own 250 baud. The CLI refuses to write a Level I BASIC tape it cannot frame rather than
  writing one that loads nowhere.

**The host, the CLI and the agent**

- **Serial:** while a peer on a socket is connected the card sees carrier and data set ready,
  dropped when it leaves; a listener takes the next caller after one hangs up, and a dialled
  line says it closed; what a slow reader cannot take yet waits, and what is lost is counted.
- **Panics:** on the desktop, a panic says which build it was and where to report it, and a
  machine-thread panic says why the thread stopped instead of "thread stopped".
- **The settings file:** a tape remembered in deck 1 comes back at start, and the RS-232
  endpoint is remembered in a `[serial]` table and plugged back in.
- **`trs80 doctor`:** a read-only report of what this computer gives the emulator: the build,
  the settings file and whether it reads, the folders, the downloader, the keyring, the sound
  output and where the system ROM comes from. It reaches no network and writes nothing.
- **The agent and MCP:** `trs80_state serial` shows what went each way, bounded, not only how
  much; `trs80 mcp` tells the client's server log its version, protocol and file root, and why
  it stopped.
- **Paste:** one rule for what has no key on a Model I and a sentence for what was typed and
  left out, in `trs80_host::paste`, used by the desktop and both phones.

**The desktop window**

- **RS-232:** the Storage tab plugs the card into a file, a socket or a listener, shows what
  went each way, saves the transcript, and the lamp tells live from idle.
- **Restart:** the confirmation says which saved states the new machine strands, and that a
  serial link stays plugged into a machine with no card.
- **The debugger:** breakpoints by address are armed, listed and removed, including those an
  agent set; the listing follows the PC and marks it; Earlier and Later page through it; the
  assembler's labels are named while its build is in memory.
- **Saving:** a recording and a saved state go through a Save dialog and say where they went.
- **Closing:** what went wrong when the window closed (an unsaved disk, a recording) is said
  when it next opens, as well as on stderr.
- **About:** the window says which build it is (version, commit, snapshot format, target),
  where to report a problem, and copies diagnostics to the clipboard.
- **Cmd-V or Ctrl-V** types what was copied into the machine at the ROM's pace.

**The phones**

- **Recording:** both media sheets record a tape on deck 0, stop, and save the take into the
  library under a free name, never over a file; a take not yet saved is said.
- **Media:** a disk or tape goes into any drive the machine has or either deck it can select,
  with write-protect, rewind and a new blank disk.
- **Setup** follows the desktop's rules, from the same model now in `trs80-host` (fitting the
  interface a RAM size needs, a drive with the controller), and sets the doubler, each drive
  and its tracks, the printer's capture, how RAM fills at power-on and wide mode.
- **Paste:** a long press on the screen types the clipboard into the machine and says what it
  typed.
- **Open-in:** every format the apps open is offered, in either case on Android; iOS claims none
  of them as its own.
- **About:** the foot of Setup says the app's version and build, the system and device, and the
  engine's version, commit and snapshot format; Copy diagnostics puts that and the machine's
  state on the clipboard, never a key, a chat or a source.

**Not done as the cards had it**

- Measuring a recording's bit cell on commit (PF-17): a 250 baud take already decodes and saves
  correctly, because the decoder measures the cell from the take's own gaps. A test keeps it so.
- Writing a Level I BASIC program from source (PF-18): it needs a Level I encoder, which the card
  leaves for later; the CLI refuses meanwhile.
- Keeping a /CMD file's title and comment text to report (PF-34): nothing showed them before.
- A `--tape1` flag (PF-16, optional in the card).
- Removing `MachineView.breaks` (DC-15): the breakpoint list is built on it.
- The phones' build scripts do not set `TRS80_BUILD_COMMIT` from git: a local desktop build
  says "unknown" too, and CI's variable reaches both bridge builds.
- Hardware keyboards on the phones are C6.33's (UI-45); here, paste only.

**To check on a device:** CSAVE on a phone, Save, then CLOAD the take; a DOS in drive 0 and a
data disk in drive 1; three drives at 40 tracks from Setup; paste from a long press; Files and a
file manager offering the app for `GAME.JV1`, a `.wav` and a `.bas`; Copy diagnostics pasted
into a note.

### Phase 5 — messages, logging and supportability

What the emulator says when something goes wrong: the file, the drive and the reason named, in
words for whoever reads them (a person in the window or on a phone, a model through the agent),
each sentence written once.

**The machine and its codecs**

- **Machine settings the core refuses** say what triggered the refusal and what to change,
  without a Rust field path: a printer with no port, an alternate character ROM of the wrong
  size, a doubler with no controller to fit.
- **INCLUDE:** an assembler with nowhere to read from says so rather than "not found"; an
  unquoted name is said as such, not as an unknown directive; a file that cannot be read gives
  the host's reason.
- **BASIC:** errors tell the source line from the BASIC line number ("line 3: BASIC line 70000
  …"), and a number too large is quoted as typed, never as 4294967295.
- **Disk images:** a file no format recognises, a DMK pointer outside its track and a JV3 track
  with more sectors than it holds each say so, with the track and side.

**The host, the CLI and the agent**

- **Causes said once:** a settings, download or keyring error no longer repeats its cause under
  "Caused by".
- **Recordings and transcripts:** saving says how much went where or why it could not, with the
  file, the same from the CLI and the window; "nothing recorded" only for an empty take. A
  machine thread that had stopped no longer leaves a recording or a disk unsaved without a word.
  Teardown spells drives "drive 0".
- **Closing the window:** the window and the CLI after it no longer both warn about one disk, and
  a disk written back on the way out is not then named as unsaved.
- **The CLI's refusals** build their lists from the catalogues: the operating systems, the
  character sets, and `disk new --format`, which now reads "unknown container …; use one of dmk,
  jv3, jv1".
- **Saved states:** read by their version first everywhere, so one from another build says older
  or newer (and to update), a tape or a file of zeros is "not a saved state this build can read",
  and a machine mismatch lists what has to match.
- **The agent** lists every word a field takes when it refuses one, from the same constants the
  MCP schema offers; the screen's modes now include `raw`.
- **Refusals for people:** what the agent tells a model (pass `type:true`, a checkpoint) is
  worded for a person in the window and on the phones.

**The chat**

- **Ollama:** a survey of models in which every question failed says how many and why, and offers
  to try again, instead of saying no model can call tools.
- **One sentence each** for the chat's repeated text, and one Ollama address sentence, the one
  that says what to type.

**The desktop window**

- **Settings:** the General tab says why nothing is being saved (`--no-config`, the window beside
  `trs80 mcp`, or the file here not being used and why). A file refused for a key this build
  does not know says it may be from a newer version, not that it is not valid TOML.
- **Restart** names each disk or tape it could not put back, and why.
- **Debug buttons** are typed actions with one caption each: the assembler's strip says Resume
  and At PC, as the debugger and the toolbar do.
- **Guidance** points at controls that are there: the Storage tab's Write all disks back, the
  Media library (F8), the "Saving disks" heading. The controller readout and the no-controller
  advice are written once for the lamps and the Storage tab.

**The phones**

- **File operations** come back from the bridge as the sentence to show: "nothing to write back"
  or how many disks were, "ejected, changes written back", the bare file name. The flush on the
  way to the background says nothing unless it fails, so it no longer covers an unread error.
- **Chat keys:** a kept key that can no longer be opened (a keystore reset, a restore onto
  another phone) says so and asks for it again, rather than reading as no key.
- **Setup:** every switch has the same caption on both phones, served by the mobile crate;
  "Presets" and "Done" on both.
- **The bindings** take their boundary sentences from the mobile crate; two error readouts are
  valid JSON whatever the error says.

**The project**

- **The installers** tell a network failure from a missing release, resolve "latest" once, and
  refuse a download they cannot check unless `TRS80_ALLOW_UNVERIFIED=1`. v0.1.0 publishes no
  `SHA256SUMS`, so installing it now needs that variable.
- **The READMEs** say what each build needs, what the commonest failures mean and what a report
  should carry; the CLI README lists `dos`, `--config` and `--no-config`.
- **`.mcp.json`** starts `scripts/trs80`, which runs a source build or an installed one.

**Not done as the cards had it**

- The window's other startup warnings (media dropped, no sound) stay on stderr; the status
  history in C6.16 is where they belong (SUP-04).
- Titles for presets on the phones (MSG-35): the desktop shows the ids too, beside the core's
  description.
- The PowerShell installer is unrun: there is no PowerShell on this machine.

**To check on a device:** a chat key after a keystore reset (Android) or a Keychain refusal
(iOS); the background flush staying silent; the captions under iOS Setup's switches. On
Windows: `scripts/install-binary.ps1`.

### Phase 6 — usability and accessibility

How the emulator feels to use on every surface: what each control says and to whom, what can be
undone, what reaches a screen reader, a keyboard, a controller or a large text size, and what
fits a phone held either way. The retro look stays.

**The CLI**

- **Help** groups the shared machine flags under headings, ends with examples, and says what a
  person needs; the developer's reasons stay in comments.
- **Every line about a run** starts with `trs80:`, and containers are named as people write
  them. A writer that replaces a file says so.

**The browser view**

- **Reset, Power and Pause** are on the page, and a disk's hint says to press Reset.
- **A screen reader** can have the screen read on request; a phone gets arrow keys it can press;
  tapping the screen no longer zooms it on iOS.
- **Refusals** are told from a lost connection, the debugger's stops are named, and an upload
  says which limit it hit.

**The chat**

- A machine call the chat could not make shows in the transcript, and a panic under a call keeps
  its words. A keychain failure while the settings are closed is kept for the hint and the next
  time they open.

**The desktop window**

- **Screen readers:** the shipped build speaks to them (AccessKit), the screen reads as text, each
  lamp says its state, and every Setup picker and tick box has a name of its own.
- **Colour:** text colours read in both themes, a failure says so in words, and the status has a
  warning level, so a restore that worked with a caveat is not drawn as a failure.
- **Messages:** what a Setup action says is shown in Setup. A failure stays on the bar until it
  is read; a click opens every recent message, to read and copy.
- **Undo:** Power and a quick load can be undone for a few seconds, and Power and Reset say what
  they did. Load waits for a saved state, and the toolbar and Setup say Save State and Load State.
- **Layout:** the toolbar wraps without drawing buttons over each other, each window opens and
  shrinks to a size that fits its monitor, and the assembler's chat opens in a panel with room
  for the conversation.
- **Keyboard:** pause, step, step over, a screenshot, full screen and writing disks back have
  shortcuts from one table, and so does the assembler (New, Open, Save, Save as, Compile, Load,
  Run, Close), shown in each tooltip as the platform writes it. A speed control that resumes a
  paused machine says so.
- **Getting started:** Open… sends each file where it belongs, and the first launch says how to
  start.
- **Media and the store:** the library tells a filter that matched nothing from an empty folder,
  scans on a thread of its own, shows and ejects what is in each drive and deck, and offers
  Open…. The store says in each row why a title cannot load, offers the switch there, and can be
  filtered.
- **The assembler:** warnings are counted on the Errors tab and each row says error or warning.
- **Greyed buttons say why:** both Inserts, the Program tab's controls and Apply. A path with no
  file says "no file there" instead of an orange "exists", and a paused machine greys
  "Load and start".

**The phones**

- **Messages:** a success leaves the bar, a failure stays until read, a tap opens the recent
  messages with Copy, and each one is announced.
- **Undo** for Power and a quick load, for ten seconds; Load waits for a quick save; a paused
  machine shows a chip that resumes it; the iOS memory cursor reads in dark mode.
- **First launch** says to press ENTER at MEM SIZE? and where software is. The store's titles can
  be filtered.
- **Setup** marks the running preset, counts the changes Apply makes, asks before unapplied
  edits go, has a Sound switch, and opens at the row of the lamp that was tapped. Each lamp says
  what its state means, and the speaker lamp is a switch to a screen reader.
- **The debug sheet and the editor's strip** offer the same five controls under the desktop's
  names.
- **Hardware keyboards and controllers:** a tablet's keyboard types into the machine by the
  desktop's rules, from a table the bridge serves; F1 to F7 and ⌘P or Ctrl+P do what the desktop's
  do; the assembler takes ⌘S, B, L and R (Ctrl on Android). A game controller's D-pad or stick
  and its face buttons drive the game pad.
- **Screen readers:** switches, tabs, sliders and Keys and Pad report their roles and state; a
  double-tap on a drawn key or pad button presses it for long enough for the ROM to see it
  (`trs80_tap`), with SHIFT's latch announced; the toolbar, pagers, chat calls and readouts are
  said in full; the editor offers Toggle breakpoint and Go to the stopped line, iOS a Breakpoints
  rotor, and a value tip is read out. Android's screen gives TalkBack its text, as iOS's does.
- **Size:** the lamps, Max, memory bytes and error rows are a finger's size, with the lamps on a
  line of their own on an upright phone; text follows the font scale and Dynamic Type, and a
  keycap's legend stays on its cap.
- **The assembler** has a Screen tab showing the live screen, so output can be watched while
  stepping.
- **Android:** a library file can be renamed; Back sends the app to the background instead of
  ending the machine; edge swipes stay off the joystick, the pad's buttons and the keyboard's
  outer keys; the chat reads its transcript only when it changes.

**Windows**

- A double-clicked `trs80.exe` lets go of the console Windows opened for it, so no empty window
  sits behind the emulator. The upload folder builds without a warning there.

**Not done as the cards had it**

- C6.19 (UI-38), docking the Debugger and Media library beside the screen, goes to the Lectern
  rework, which docks them into its inspector.
- C6.40's side-by-side source and screen on tablets goes to the same rework's tablet column; the
  Screen tab is on every device now.
- C6.05 lets go of the console rather than building a second, windowed binary: no change to the
  archives or installers. The console still flashes for a moment. It is unconfirmed until tried
  on Windows.
- Android's literal font sizes are left: they are in sp and already follow the font scale. What
  was fixed is text that did not fit what it sat in.

**To check on a device:** messages and their announcements; the first-run tip; the paused chip;
Setup's preset mark, discard question, Sound switch and lamp scroll; the store filter; typing on
a tablet keyboard and a controller in a game; TalkBack and VoiceOver on Setup's switches, the
tabs, Keys, the drawn keyboard (PRINT typed by double-taps), the editor's breakpoint actions and
the screen; the hit areas and the lamp row on an upright phone; font scale 2.0 and the largest
Dynamic Type; the Screen tab while stepping; Back and edge swipes on Android 10 with gesture
navigation. On Windows: a double-click opens one window, and `trs80 run` still prints.

### Phase 7 — duplication and consistency

Rules that were written two or three times, in the desktop window, the CLI, the agent and the
phones, now live once, in the lowest crate that can hold them. Behaviour is unchanged except
where noted.

**Tapes**

- **`trs80_tape::Format`** gives the three tape containers one table and one dispatch, as the
  disk crate has: names, extensions, the way into and out of each, one lead-in and one error
  type, with a `.wav` refusal folded into `TapeError`. The host, the agent and the CLI use it
  instead of their own copies; `tape info` decodes once rather than twice.

**What the front ends draw**

- **Lamps:** which lamp is lit, and why, is decided in `trs80_host::lamps` for the desktop and
  both phones. Each keeps its own icons, colours and words.
- **The screen's colours:** the phosphor, green and scanline shading are coloured once, in
  `trs80_host::screen`; the desktop builds its `Color32`s from the same bytes the phones hand to
  a bitmap, and the app icon's phosphor is held to it by a test.
- **The assembler's syntax colours** are one table in `trs80_asm::hl`. **On both phones**,
  register names in the light-theme editor are now drawn in the darker `B34700` the desktop
  already used; the old `E36209` measured about 3.5:1 on white.

**Files and loading**

- **The CLI** reads files through `read_file` and `read_text`, beside `write_file`. A missing
  `--rom-image` or `--disk0` is now named as `reading /path`, not as a quoted Rust string.
- **Opening a file a person named** goes through `Agent::file_at` (and `trs80_agent::file_at`):
  the root moves to the file's folder and comes back afterwards, on a failure too. The CLI's
  `--load`, the media library, the desktop's Load and state files, and the phones' library all
  use it. A folder that cannot be opened now reads `<folder>: <reason>` everywhere; the CLI said
  `opening <folder>` with the cause underneath.
- **`Media::load_kind`** is the one table from a file to the agent's load kind.

**The chat**

- **Provider formats:** Messages, Chat Completions and Ollama share their replay rule, the
  function-tool JSON, the reply prelude, the kept-field filter and the call-id fallback. The
  request and reply JSON is byte-identical, checked by a probe against the commit before.
- **Settings:** the flow (pick a provider, Save as check then keep then use, Forget, the model
  list, filling a model in, the hint, the Ollama confirmation) is one controller,
  `trs80_chat::form::Settings`, and the desktop's Chat tab runs on it. A test pins that an Ollama
  address dressed as this machine (`http://localhost:11434@evil.example`) is never sent anything.

**Structure and tests**

- **The window's restart and settings-file code** moved from `lib.rs` to `settings/apply.rs`.
- **The CLI's integration tests** share one `binary()`, `hermetic()`, `cmd_file()` and
  `Scratch`; every scratch folder now cleans up after a failure. The core's tests use their own
  `common::machine`, and the BASIC differential test takes `TXTTAB` and `VARTAB` from the crate.
- **Removed from the phones:** the `peek`/`poke` chain and the registers text readout, which
  nothing called. Text readout 3 stays reserved.

**Not done as the cards had it**

- C7.06's phone half goes to the Lectern rework, which moves the chat form into Settings on
  every platform: Android's and iOS's Chat pages are to be built on `trs80_chat::form::Settings`
  there (L5.02 and the iOS equivalent), not ported twice. Until then the phones keep their own
  hints, key-shape wording and Ollama address.
- C7.02 put the shared rules in `trs80-host` and `trs80-asm`, as the item cards say, rather than
  in a new crate as STR-24 suggested.
- C7.03: the BASIC differential test and the icon crate still copy the core's boot helpers;
  sharing them needs a test-support feature, which the card marks optional.
- C7.05: each format's tests keep their own `tools` and `conversation`, which test different
  tools and models on purpose.

**To check on a device:** the light-theme register colour in both phones' editors.

### Phase 8 — correctness and hardening, low priority

The low-priority bugs and hardening, all test-first where something was broken. Most are small;
a few change what a script or an agent observes, and are marked so.

**The machine**

- **The floppy controller** seeks, interrupts, resets and checks write protection in the order
  the FD1771 does, and a write lands on the drive it was meant for or reports that it stored
  nothing.
- **A restore** no longer re-sends events collected before it, nor leaves a pending run dated in
  the future; five small deviations from the hardware are put right (text arrows, the cassette
  unit, the printer lamp, the serial transmit gate, prefix chains).
- **An interrupt in mode 0** takes 13 T-states, as in mode 1.
- **A settings file or a saved machine** is held to the same glyph-line and track limits as
  the setup windows.

**The codecs**

- **The assembler** bounds what a source can ask of it (INCLUDE breadth, segment growth),
  refuses a value too big for its directive instead of cutting it, refuses a Windows device
  name in INCLUDE however it is spelled, reads `(IX)` as `(IX+0)` and `&` as AND, and puts four
  small diagnostics right. The highlighter takes a margin word as a label only where the
  assembler does.
- **A `^` in a BASIC string or REM** lists back as `^`, not `[`.
- **A disk image of more than 255 tracks** is refused, not cut short; a data mark past 64K is
  never found at a wrapped offset.
- **The tape codecs** count with checked arithmetic and refuse a `.wav` they cannot hold; the
  tone analysis hears noise as noise and lets two files share a tape.

**Files, downloads and the network**

- **`media::place`** refuses what Windows reads as a drive, a stream or a device, by one rule in
  core, and never replaces a file that appeared meanwhile. The media library says when its
  folder cap left folders unread.
- **Every transfer has a most it will read,** on the desktop and on both phones; wget tries
  once, and a download is stopped at its limit whatever the tool does.
- **Programs handed an API key** (the keychain tool, keyed curl) are the system's own, not
  whatever comes first on `PATH`. Plain downloads still use `PATH`.
- **One image in two drives** is written by the first drive alone: the second copy goes in
  write-protected. The README says which processes can read a kept key.
- **The RetroStore** fetches a title it lists twice once, and stops asking.
- **`dos fetch`** holds a zipped image to the catalogue's size before inflating it.

**The runner and the agent** (observable)

- **A run another caller cancels** is told `cancelled`, not that it timed out.
- **A machine slowed far down** still reads its mailbox every few milliseconds; a speed the pacer
  cannot keep is refused everywhere, the phones included.
- **A drive or deck the machine does not have** takes nothing, and listings leave it out rather
  than call it empty.
- **Resume** steps off a breakpoint under the program counter however the machine came to stop
  there.
- **The agent** refuses argument combinations it would have ignored, says when a memory write did
  not store, refuses a reversed watch range, and trims its delta echo. The model is told that
  what it reads is data, never instructions, and each skill goes into its prompt as one short
  plain line.
- **The assembler's report** keeps a constant's whole value, negative ones included, and the line
  that wrote FFFF owns it.

**The CLI and the browser view**

- **`--upload-dir` alone** takes uploads from this machine only, as its message always said;
  `--ei false` leaves a remembered disk out; a file name that says nothing is refused.
- **A preset** keeps what fits any machine wherever it is picked; a SYSTEM tape with overlapping
  records is refused.
- **Every HTTP reply** refuses to be framed, sniffed or named in a referrer, and the docs say what
  loopback trusts and what plain http shows.
- **In the browser view** a held letter or Backspace types once, as a held arrow does.

**The chat**

- **Each downloaded skill file** is held to the size and git blob hash its commit lists.
- **Ollama** is sent a call's arguments only as an object, is heard when it answers 200 with an
  error, and a sent reply counts whole towards the conversation's size.
- **A late answer** no longer overwrites a newer settings check or skills download.

**The desktop window**

- **The key kept is the key that was checked,** and the key and address fields are held while
  the check runs.
- **In positional mode** the machine's SHIFT follows the host's.
- **Setup** leaves what was just touched where it was put, with a note instead of snapping it
  back, and asks about a restart only while there is one to ask about; drawn inside the main
  window it has its footer.
- **The media panel:** a failed swap says the old disk came out, a read-only disk stays
  protected, a protect tick survives a restart, and a library label is found in the library
  first.

**The phones**

- **The bridges:** every entry that takes a handle is `unsafe` to call, every unsafe block says
  why it holds, both lint for it, and a frame is copied only into room for it.
- **The pad** keeps a key two controls hold until both let go; **the sound ring** can no longer
  have a flush undone by a pull.
- **Register pills** light a stop's changes once, not again each time they reappear.
- **Screenshots** are named by the library, so two in a row are two files.
- **iOS** puts the machine away once per departure and removes a file's Inbox copy once it is in
  the library.
- **The storage sandbox** refuses a link that leads out of it, or to nothing, as the agent's does.
- **A chat or store job the app cannot read** is answered by its ticket instead of dropped; the
  store's requests go out in the chat's shape, so each app has one carrier.
- **Android:** chat keys are sealed by a Keystore key that needs an unlocked phone (where there
  is a lock screen) and StrongBox where there is one, older keys moving over when read; an
  error in a CRLF source is selected where it is; a stored button code past 255 is repaired;
  the activity keeps a task of its own; a saved chat provider no longer offered gives way to the
  first; the bridge says when the lamps or a skills path cannot cross.

**The project**

- **Unsafe code** is forbidden workspace-wide, in one table; the CLI denies it and allows it in
  its Windows console check alone.
- **Releases** carry a build attestation per archive, stay a draft until complete, are built
  with a named toolchain and no cache, and fail if a Linux binary needs a glibc past 2.35; the
  arm64 Linux builds move to Ubuntu 22.04 for it.
- **CI** pins cargo-audit and the Z80 test-vector commit; Dependabot proposes updates for the
  actions, the three lockfiles and Gradle.
- **`SECURITY.md`** says how to report a problem privately; a `.mailmap` gives the history one
  identity; the root `.gitignore` ignores signing material and `.env`; the Android README's
  wrapper instructions keep the pinned Gradle.

**Not done as the cards had it**

- **SEC-43's verification metadata** is deferred: generated on one OS it lacks the others'
  aapt2 checksums, Dependabot cannot update it, and it is thousands of lines. The wrapper
  instructions landed.
- **SEC-11 and SEC-25** keep the run token in the page and the URL (decision 6); the docs say
  what loopback trusts and that off-loopback is unencrypted.
- **BUG-96's labels for files under linked folders** were dropped: the library scan never
  follows a link, so no such label is made, and following links would let a planted link bring
  in files from anywhere (decision 6). A test pins it.
- **BUG-89** mounts a second copy of an image write-protected rather than refusing it, so it can
  still be read.
- **SEC-40:** the installers do not call `gh attestation verify`, since releases before 0.2.0
  carry no attestation and `gh` may be signed out.
- **SEC-34:** `unsafe_from_index` keeps its name until C11.01 (STR-45).
- **Found already done** on re-checking: the controller in Apply's change list (C3.41), the
  JNI audio pull's bound (C3.48), the doubler with the controller (C4.18), `nativeChatDo`'s
  refusal, the phones' atomic source, state and serial writes, and the iOS editor's source list
  after Save.

**To check on a device:** on Android, a chat key saved before this phase still opens and is
moved, and a new one round-trips; launching, Open with from Files and the recents list behave
as before with the empty task affinity. On both phones, the register pills light once. On iOS,
a file opened from another app leaves nothing in Inbox.

**For the owner on GitHub:** private vulnerability reporting, immutable releases, a `v*` tag
ruleset and Dependabot alerts are repository settings. The attestation, the draft release, the
pinned toolchain and the glibc floor first run on the 0.2.0 tag.

### Phase 9 — features and polish, low priority

The low-priority gaps in features and the polish on every surface. Fixes are test-first; most of
the rest extends something that was half there.

**The machine and the codecs**

- **The RS-232 card** sends and receives only the bits a word has, and the host counts what the
  card drops.
- **A verify** reads only the ID fields its controller can read, and the FD1791 compares the
  side when told to.
- **The settings file's `[machine]` table** reads the flags' spellings as well as the code's.
- **The system ROM is named by its SHA-256** in `trs80 doctor`, the Settings window and the About
  text, and an unknown one is said once. The jumper is shown in words, and CG2 and LDOS are
  described as the others are.
- **The disk crate** says how far each container carries mixed density on one track.
- **The WAV reader** takes 64-bit float, A-law and µ-law, as Audacity exports them.
- **Sound plays** on a device whose default format is neither float nor 16-bit.

**The CLI, the agent and the browser view** (observable)

- **A RetroStore title** that comes only on tape or as BASIC is loaded, not refused.
- **`trs80 dos` and `trs80 media`** search the folders a settings file saved; `dos add` compares
  an image with the catalogue's size and digest; `--media-dir` says where it does nothing.
- **The CLI says when a flag does nothing.** `run`, `asm` and `basic` print no protocol header,
  and `serve`'s link works on a wildcard bind.
- **The agent** lists its watches and removes one at a time, stops a recording, saves a program
  as a `/CMD`, names the folders `list media` could not read, makes a blank disk as the machine
  would format one, and searches memory. A picture a tool returns reaches a chat model that can
  see one.
- **`trs80 serve`** says which build it is, and can log its requests. The browser view's buttons
  suit fingers, its polling waits for the last frame on a slow link, and it rests in a hidden
  tab.
- **The chat** says when earlier parts of the conversation are left out to fit the model's
  context.

**The desktop window**

- **A new blank disk** follows the drive and the doubler, a random RAM fill keeps its seed, and
  a source loaded from the window is mapped as loaded.
- **The chat** says where the model's saves go and whose each turn is. Its settings take Enter,
  ask before Close drops a typed key, and name the model. Shift+F12 goes straight to it.
- **The speed control** shows which speed is chosen. The Start from row is marked when another
  machine is picked.
- **The names, readouts, buttons and lamps** say what they are. One state is described in one
  way, and Settings and the Assembler each go by one name.
- **Lists grow with their window,** and loading BASIC is explained one way.
- **The breakpoint dot** has its own lane, and the editor's dialogs start beside the source.
- **Settings' tabs** sit in their three kinds, and its lists mark what is set. Full screen closes
  Settings first, and its notes and warnings stay beside the rows they are about.
- **The window says why the machine stopped.** Decks go by BASIC's numbers, and F6 or F7 with
  no slot named says so.
- **The editor's tabs** mark what is new since they were last looked at.
- **The chat** counts the seconds an answer has taken.

**The phones**

- **Both say Settings, Save State and Load State.** Done sits on the right of every sheet.
- **What the printer printed** can be read and cleared on both phones.
- **A state saved on another machine** names the machine it needs.
- **Pad is shown chosen while the pad is on.** On iOS the pad's settings open at half height,
  with the pad still answering behind them.
- **The chat:** the key can be shown to check a paste. Error rows can be selected, and iOS
  marks them "Error:". iOS's prompt grows to four lines. Android says why Send waits while an
  answer comes.
- **The debugger says when the CPU is halted** and how many audio frames were dropped. The
  diagnostics report counts them too.
- **The picture's switches** go by the desktop's names. A first launch has the scanline gaps
  on, as the desktop does.
- **Android:** a file being copied in shows while it copies, and the key picker marks and finds
  keys. The stick tells TalkBack where it is held, and the editor takes a light or dark switch.
- **iOS:** a failed start can start a 16K machine without a relaunch, and the failure screen
  names the build. Keys grow on a wide screen, and the debugger's dumps stay in line.
- **The README** has one table of what each front end remembers across launches.

**Not done as the cards had it**

- **PF-46's tape half** is deferred: building a SYSTEM or BASIC tape from memory needs a request
  field to say which. The `/CMD` half landed.
- **PF-60:** a new blank disk follows the drive and the doubler. No density or track pickers were
  added beside the button.
- **PF-62:** the speed control has no Paused segment. The Pause button and the dimmed slider
  already show a pause.
- **UI-81:** loading BASIC still types `NEW` first, and the hint now says so.
- **UI-83:** the hint that changes while chat settings are open is the desktop's alone.
- **UI-86 and MSG-64:**
  - The phones' toolbar captions stay "Save" and "Load", with "Save State" and "Load State"
    spoken.
  - The phones' lamp words wait for the string catalogue (C10.20).
  - The no-keyring note waits for C10.15.
- **PF-54:** on the phones the RS-232 card is said to connect to nothing yet, rather than given
  network endpoints.
- **DC-32:** the `details()` keys stay and are documented. `more_symbols` and `refs` are gone.
- **INC-45:** the phones do not start keeping the speed or the loaded media. The table says
  they don't.
- **Found already done** on re-checking:
  - INC-40 and DUP-23: Resume everywhere, and Over on both phones (C5.10, C6.32).
  - INC-47: Keys chosen on Android, one speed caption, shot names that cannot collide, and no
    "written back" when nothing was (C5.12, C6.35, C8.30).

**To check on a device:**
- **Both phones:**
  - the printout row after `LPRINT`;
  - the HALTED line after `DI` then `HALT`;
  - the key field's Show and Hide;
  - long-pressing a red chat row;
  - scanline gaps on a fresh install.
- **Android:**
  - the adding row during a large copy;
  - a theme switch with the editor open;
  - TalkBack on the stick.
- **iOS:**
  - the pad's settings in landscape;
  - the prompt growing to four lines;
  - Start a 16K machine after seeding `config` with `{bad`;
  - keys on an iPad in portrait;
  - the dumps in Split View.

### Phase 10 — messages, logging and support, low priority

The low-priority wording, diagnostics and support aids. Every rewording moved the tests that pin
it in the same commit; fixes are test-first.

**The machine, the codecs and the assembler**

- **A character generator of the wrong size** names which one and how big it was.
- **The assembler names what it refused.** Instruction forms are written one way, and DS and
  ALIGN state their ranges. A bad number says what is wrong with it, values are written one way,
  an overlap says what to do, and the END hint is written once.
- **The agent says machine events in words,** not as Rust names.
- **A BASIC program too big** says where it ends, the slack BASIC keeps above it and that the top
  is MEMSIZ.
- **A disk layout's refusal is an error like the others,** and it talks of sides.
- **WAV errors** say what and where. A short format chunk is said as short, truncated input is
  said one way in every codec, and a tape's dropouts are given in seconds.

**The host, the CLI, the agent and the servers** (observable)

- **An audio stream error is said once and kept.** The agent's audio state says what the device
  dropped. Opening the device says which stage failed: the configuration, a format it cannot
  write, the stream, or the thread.
- **Speeds are described one way** in the help, the docs and the schema. wget and PowerShell say
  why a transfer failed, and a `--media-dir` that is not there is said.
- **A RetroStore failure says "could not" once,** and every reason a title is blocked has a
  subject.
- **The CLI's help agrees with its parser.** `mcp`, `serve` and `tool` say they leave
  `./trs80.toml` unread, and a taken port says to bind another.
- **Every cut list says what it left out.** Break and unbreak say what happened, and the chat's
  model is not told to use command-line flags.
- **A machine that stopped, and a missing downloader, are each said one way.** The editor's load
  line names the debugger's buttons.
- **The web server names every status it sends** and quotes the Host it refused. A short upload
  is said to be short, a call's 413 states its limit, and a run with no token says so and prints
  no token link.
- **The chat:**
  - A provider's error keeps its HTTP status.
  - An unreachable Ollama is asked after at its address.
  - A GitHub 403 is the rate limit only when it says so.
  - The skills say a copy in another format, one that cannot be read and one that cannot be
    written, each as it is.

**The desktop window**

- **One dash, one ellipsis and no Markdown backticks** in everything it draws, checked by a scan
  that follows a string onto its next line. With no keyring on Linux, the chat settings say how
  to get one.
- **A recording that lost transitions is said one way,** with what to do.
- **The toolbar's 1x and Max say what F2 and F4 say.**
- **A disk is named by its file in and out.** The store's Boot and the library's Load and start
  add to what the load said instead of replacing it.
- **The DOS row has no trailing space,** and its hint names the folder typed on the Storage tab.
- **The path hints** name every extension they take.

**The phones**

- **The quick save is a `.state`,** as the desktop names one. An older `quick.snap` is moved to
  it when a machine starts, and the desktop's picker opens either.
- **Release builds keep line tables** for crash reports, and both READMEs say what to archive
  per version.
- **A readout from the library that will not parse is said,** once per readout. So are a folder
  that cannot be made and a store picture that does not decode. Each request carried leaves one
  debug line with no header, body, key or query. Android's log never fails the call it
  describes.
- **The pad's repairs** name buttons as the sheet does. File errors carry no sandbox path, and
  Android says a failed add or open as iOS does.
- **An audio failure** says the system's reason and, on Android, the state the track was left in.
  iOS says, as sound comes on, that the silent switch still applies.
- **The chat key's lines** are sentences said one way. iOS says a Keychain status in words.
- **Android writes numbers with a dot** whatever the phone's locale.
- **One RetroStore title is "1 title".** iOS's start failure says its headline once. Android
  says "this device". Both have one name under the icon, and the Max switch reads Max on both.
- **String catalogues:**
  - What the Android app draws comes from `strings.xml` (112 strings).
  - iOS lists its labels and status sentences in `Localizable.xcstrings` (134 keys).
  - Tests on both keep new literals out.
- **The lowercase modification and the Expansion Interface** are described one way on every
  front end, from the core.

**Not done as the cards had it**

- **MSG-60:** the chat's error rows keep "<provider>: <sentence>". Lowercasing a failure would
  have turned GitHub and Ollama into "gitHub" and "ollama".
- **MSG-75:** the agent keeps `drive0` and `deck0` as readout keys, and sentences for people say
  "drive 0". The two whereabouts tables merge in C11.13.
- **C10.03:** `Tok::Num` keeps showing its value, and `&HZ` stays AND.
- **C10.07:** a stream error reads "trs80: audio stream: …", and only a device that has gone
  marks the stream dead.
- **C10.10:** the agent's root refusals do not name `--file-root`, because the in-app chat sees
  them too.
- **C10.11:** a tape unit reads `deck0`, and a boolean `true` or `false`.
- **LOG-42:** iOS's request line is public, where the card asked for a private path. The paths
  are the providers' and the store's fixed endpoints, and the query, where a key could be, is
  dropped.
- **MSG-77:** the app's name under the icon is "TRS-80" on both. The full name stays in Settings'
  About and in iOS's bundle name.
- **MSG-78:** strings with a value in them, and strings built in plain Kotlin that the JVM tests
  call, stay in code. Sentences both apps share are the library's.
- **Found already done** on re-checking:
  - LOG-28's folder cap (C8.15).
  - LOG-33's summed-up drop (C6.16).
  - INC-41's version check and its Load that waits for a save.
  - LOG-44's log sections, and the phones showing the pad's repairs.
  - Most of MSG-66 and MSG-76: the Sound lamp, the state file's wording, the library cap, Reset
    and Power speaking, the write-back sentence, the no-settings reason, the provider-aware
    Save tip and the waiting button's tip.
  - REV-09's 400 and 411 phrases.

**To check on a device:**
- **The desktop:**
  - 1x and Max saying what they did;
  - Boot from the RetroStore over a disk the machine wrote to;
  - the DOS hint with a folder typed.
- **Linux:** the no-keyring note in the chat settings, which CI's Linux job also tests.
- **Windows:** a PowerShell download that fails.
- **Both phones:**
  - a quick save made by an older install, loaded after the update;
  - the debug lines (`adb shell setprop log.tag.trs80 DEBUG`, or `log stream --level debug`)
    while the chat or the store makes a request;
  - every screen, for text that changed by mistake in the move to string resources.
- **Android:**
  - a German locale's status bar and sizes;
  - the name under the icon;
  - a release bundle's `native-debug-symbols.zip`.
- **iOS:**
  - sound switched on with the silent switch set;
  - the start-failure screen after seeding `config` with `{bad`;
  - the Max switch;
  - an archive's dSYMs.

### Phase 11 — duplication, consistency and dead code, low priority

The low-priority consolidation, tidy-ups and dead-code removal. Behaviour is unchanged except where
a fix says otherwise; fixes are test-first. It began with a `cargo-machete` run: the workspace
was clean, and the two phone bridges still depended on trs80-core, which they reach through
trs80-mobile. That dependency is gone.

**The machine and the codecs**

- **A machine says its own disk side and drives.** The key table is one table, and the catalogue
  enums read their names one way.
- **What a register cell says to a screen reader is built once,** by the core.
- **A cassette deck reloaded from a snapshot equals the one saved** (fixed). Its accelerator
  fields no longer count for equality.
- **Dead code gone:**
  - fifteen core accessors, a variant and nine serde derives nothing used;
  - the trace's SP, which nothing read;
  - five indirections;
  - a tape length nothing read.

  Test-only helpers now compile for tests alone.
- **The register readout uses the z80 crate's flag names and shadow pairs.**
- **The assembler's mnemonic list and branch rule sit beside the encoder,** checked against it.
- **The highlighter marks a `$`, `%` or `&H` number too large to read as bad,** as the assembler
  refuses it (fixed).
- **BASIC's pointer addresses and default TXTTAB are trs80-basic's.** The token table's fallback
  is one function.
- **A disk image walks and counts its own sectors,** and JV3's last flag bit is checked rather than
  excused.
- **The tape crate has one flat error type,** as the disk crate has.
- **The preset names are held in both directions:** every name `preset` answers to is listed, and
  every listed name is a preset.

**The host, the CLI, the agent and the servers**

- **Said once, by the host:**
  - a DOS name's system and image;
  - the lowercase extension;
  - a file size and a kind's heading;
  - which names are assembly sources;
  - the speed slider's ends;
  - a disk's extensions;
  - a slot's label.
- **trs80-host members nothing called are gone.**
- **A store request says how long it may take.** The store tab's words are the store crate's, for
  every front end, and the store's and the skills' requests each have a name.
- **Said once, by the agent:**
  - a reply's text after its header, and its repeated reply, idle-stop, source, entry and typing
    pieces;
  - which bytes read as ASCII;
  - where an address is;
  - the nearest-symbol line.

  A program's segments are written and checked by one function. The agent's file checks move
  out of the wire contract into a module of their own.
- **The browser-view server drains a refused body in one place.** The page's typeable keys come
  from the core.
- **The MCP schemas' region text is one constant.** The CLI reads remembered drives through
  `Loaded`.
- **What trs80-core re-exports is imported from its root,** across the workspace.

**The chat**

- **A request becomes what the host carries through one conversion,** and a success is one test.
- **A fetch is handed out in one place,** and a provider says whether its model list needs the key.
- **Keeping downloaded skills, and using the kept ones, is the chat's,** for the window and the
  phones.
- **The time limits:** Ollama's reply limit has a name of its own, and the 20 seconds a short
  request may take is one constant.

**The desktop window**

- **Drawn by one helper each:**
  - the Setup tabs' rows, combos and checkboxes;
  - a path field with its Browse button;
  - a text button, a tab and a drawn button.
- **The chat and store tabs carry their background work through one courier.**
- **Its colours are in its theme.** Its keyboard handling is in `input.rs`, and the function keys
  it keeps are one list, held to the hotkeys.
- **The model's edits are recorded by the editor's own methods.**
- **The window imports egui directly.**

**The phones**

- **Each app is held to Rust's values by its contract tests:**
  - Ollama's address, which now comes from the bridge;
  - the pad's fallbacks, ranges and clamps, and the shift code;
  - the pixel aspect and the sample rate;
  - every key read from the machine's JSON.
- **A line's highlight spans reach the apps in UTF-16 units,** as their text views count.
- **The bridges say once:** a null return, a string-or-why answer and a chat guard.
- **Every JNI entry point is in `jni_bridge.rs`,** and strings from Java are read one way.
- **Each app's contract tests hold that every bridge binding is called from the app.**
- **Unused declarations gone:** Android's `ScreenWith`, `Phosphor` and `BarPadding`, iOS's
  `Palette.phosphor`, the eject icon, and iOS's `Machine.closed`.
- **Each app names its stored settings once:** Android's `Prefs`, iOS's `Stored`. The values are
  unchanged, so nothing kept is lost.
- **JSON helpers:**
  - Android reads JSON through `objects()` and `text()`;
  - iOS parses objects through `jsonObject`;
  - a Machine method that is one answer from the handle says so.
- **Unused build pieces gone:** Android's dependencies, its instrumented-test set-up and three
  imports nothing used, and the iOS build script's unreachable macOS arms.
- **Each mobile test suite has a file of its own.** A test holds the two apps' icon sets to the
  same coordinates.

**The project**

- **The release check reads every place the version is written.** Android's minimum API and its
  ABI pairs are each written once.
- **A test run leaves nothing in the temp directory;** it left 90 folders. Test helpers written
  more than once inside a crate are written once.

**Not done as the cards had it**

- **DUP-64:** the editor's layout split stays in each app. It runs on every measure pass, and
  Android's JVM tests cannot reach the bridge.
- **Values held by tests rather than read at run time:**
  - the phones' speed caption, the pad's ranges, the pixel aspect and the sample rate are held
    by contract tests;
  - Android's operation numbers stay plain numbers, held the same way.
- **Kept per app, or kept apart:**
  - the shift latch and the keyboard's fallback palette;
  - the desktop's and the phones' agent factories, since only the desktop checks a planted chat
    folder;
  - the record icon, whose controls are text buttons for now.
- **Left where they are:**
  - the MCP schemas, in `trs80-mcp`, beside the tests that check them;
  - Ollama's request times, in `ollama.rs`;
  - the RetroStore's two reply loops and the two hex formatters;
  - CI's three package lists, since sharing them needs a composite action only GitHub can run.
- **No test-support features** expose one crate's fixtures to another's tests, and the two
  bridges' icon tests stay apart.
- **Found already done** on re-checking:
  - DC-22, which is moot since "From file…" came back;
  - DC-38;
  - STR-63;
  - DUP-54;
  - the agent's BASIC literals;
  - the CLI's `may_write`.

**To check on a device:**
- **Both phones:**
  - the code editor's colours on a line with accented characters in its comment;
  - the stored settings surviving the update: look, sound, keyboard, pad and the first-run tip;
  - the pad sheet's sliders.
- **Android:** a release build after the dependency removal, and the Rust build log naming API 26.

### Phase 12 — file splits and module moves

Every pure restructure, held until the behaviour work was done. Each series is one commit per
module moved, with nothing but the move in it. Tests keep their names, and the tests that read
source files by path follow the files. Nothing a person can see changes, except where an entry
says otherwise.

**The machine and the codecs**

- **trs80-core:**
  - the bus is a folder: the Expansion Interface, the ports and the activity stamps each have a
    file, and the tests have theirs;
  - the machine's stop and snapshot types, and the screen's text decoding, have files of their
    own.
- **Machine answers for its video, floppy controller and watchpoints.** Nothing outside the core
  reaches through `hw` any more. The devices' half of a reset is `Hardware::reset`.
- **The register readout's presentation leaves the core for trs80-host,** which every front end
  already uses.
- **The assembler's diagnostics, INCLUDE handling and pass each have a file.**

**The host, the CLI, the agent and the servers**

- **trs80-host:**
  - what a front end reads, the machine's context and the session each have a file;
  - its error enums are all thiserror's, and a pure wrapper is transparent;
  - its tape error is `DeckError`, which no longer collides with the tape crate's.
- **The CLI:**
  - its 2,283-line `main.rs` is a module per subcommand, with the machine flags, the session,
    output, files and containers beside them;
  - its subcommands share one folder rule.
- **The agent:**
  - one file per tool;
  - the editor's line map and breakpoints apart from the build.
- **The web server's request handler** reads a head, applies its gates and hands each route to a
  method of its own.
- **The chat's skills** are a folder: GitHub, the kept copy and the tool.

**The desktop window**

- **Out of `lib.rs`:**
  - the screen pipeline;
  - file routing;
  - the Storage panels;
  - slots and programs;
  - the toolbar and the status bar;
  - the window's icon.

  Each took its tests with it. A write-back's failures are put into words in one place.
- **The editor and the chat are folders,** along their highlighter, tip, caret, gutter and panel
  seams, and their keys, form and transcript.
- **Setup is a folder of tabs.** The Machine tab is four sections, each a method, so the Lectern
  rework can frame them anew.
- **Shared widgets and the file dialogs are in `widgets.rs`.** The debugger, the library, the
  Storage panels and the Program panel each keep their own state.

**The phones**

- **The mobile crate's `emu.rs` is a folder,** by subject.
- **Both apps lay their files out alike, under the same names:**
  - Machine is the handle;
  - the debugger's readouts, the keyboard's layout, the pad and the library have files;
  - so do the chat and store models, each sheet, the toolbar, the status bar and the shared
    controls, the editor's model and its build;
  - Android's root composable is in `ui/`.

  `CONTRIBUTING.md` names them.
- **The lamps' and the activity colours are served by Rust, by role, for light and dark.** Each
  app keeps today's values as its fallback, held to Rust's by a contract test.
- **Android's Rust build is a script of its own.** The three shell scripts share one cargo
  search, which now honours `CARGO_HOME`.
- **The C header's input sources are an enum,** like its other constants.

**Not done as the cards had it**

- **STR-54, the desktop crate, is deferred:**
  - since C11.15, the chat crate, which both phones link, uses `fetch`'s request type and
    `keychain`'s key check;
  - the move first needs `fetch`'s request model split from its runner.
- **Test modules kept whole:**
  - the CLI's unit tests, which parse whole command lines and share their helpers;
  - the mobile crate's, which share a machine, a scratch library and fake carriers.
- **The window's message shape:** it keeps its three levels, and the editor keeps the agent's
  `Said`, which the phones share.
- **Kept where they are:**
  - the agent's `disk_format_of` is not reused by the CLI;
  - the phones' presets went to `Machine`, not `KeyLayout`.
- **Optional, and not done:**
  - splitting the Z80's `exec.rs`, which sits on the hot path behind the single-step vectors;
  - generating the C header with cbindgen.
- **Found already done** on re-checking:
  - the transparent `FetchError::Io` and `ToolError` wrappers, and `LayoutError`'s `Error`;
  - the CLI's address flags and disk helpers;
  - the agent's reply helpers and segment writer;
  - the web server's drain;
  - one store transport;
  - the source listing's move to `Library`.
- **One commit is over the 1,000-line limit:** Android's 437-line root composable, moved whole.

**To check on a device:**
- **Both phones:**
  - each sheet opens as before: settings, media, debugger and pad;
  - the lamps and the drive light in light and dark mode.
- **Android:** a build from Android Studio, which now runs the Rust build from
  `gradle/rust.gradle.kts`.
- **iOS:** a build from Xcode, whose build phase now sources `scripts/find-cargo.sh`.

### Phase 13 — documentation and close-out

Documentation last, so it describes the code as it ended up. One fix landed with it, found by a
card that only meant to correct the guide.

**The fix**

- **The BASIC readout's `CURLIN` is the line being run.** `trs80_state what:["basic"]` read it
  from `40A7`, which holds the input buffer's address, so it always said `41E8`. Level II keeps
  the line at `40A2`, with `FFFF` at the prompt.

**What the agent and the servers are told**

- **A `call` puts back its registers, and nothing else:** what the routine wrote to memory and
  the screen stays. The schema, the MCP instructions and four replies said it left the machine
  as it was.
- **The agent's guide:**
  - names all nine debug ops, every `until` and every `echo`, held to the code by a test;
  - says an armed watch stops any run that touches it;
  - names the pointers the BASIC readout prints;
  - gives a recipe for holding BREAK through a disk machine's boot.
- **Each request type says everything its tool does,** with its caps on the fields they limit.
  The MCP descriptions name disks, serial, events, `/CMD` and the media library.
- **The README has a section, "What an agent can reach":**
  - one file root;
  - only a media folder you named;
  - what `serve` binds, and when it takes uploads.

  The web server's docs list its six routes and describe its uploads.

**The command line and the window**

- **The CLI's help:**
  - `--load` names `.asm`, `.z80` and `.cmd`;
  - the tape-speed help says 500 for Level II and 250 for Level I;
  - `--file-root` names every subcommand that drives the agent, and says a typed `--load` path
    is not confined by it.
- **The CLI README lists its eleven test files.**
- **Every list of the window's keys names F8, F12 and Shift+F12,** the Input tab's among them.
  A test holds the tab to the hotkey list.
- **The window's README shows `run` with its seven arguments,** and calls F10 the Settings window.
- **The README describes the assembler window:**
  - opening it;
  - Compile, Load and Compile & run;
  - breakpoints on source lines;
  - its panes;
  - how it differs from the F9 debugger.
- **The settings banner and the docs name the save controls** as the window labels them.

**The phones**

- **The C header, both `Machine` classes and the mobile crate say which calls wait** for the
  machine thread, and for how long.
- **The chat and debugger readouts' fields are listed once.** Five copies had drifted apart.
- **Android's docs describe the teardown, the reconfigure and the ABI narrowing** the code has.
- **iOS's README builds for the simulator without a team,** and lists every file the contract
  tests read.
- **What both apps decide alike is said once,** in the mobile crate's README.

**The project**

- **`CONTRIBUTING.md` says:**
  - how to check a change, with CI's commands and the test switches;
  - how a release is cut, and the six places the version is written;
  - that each explanation has one home;
  - that prose is British.
- **Bug and feature forms for GitHub issues.** The bug form asks for `--version`,
  `trs80 doctor` and a `TRS80_LOG=1` run.
- **Every release archive carries `NOTICE.md`,** which now names the ROM images compiled into
  every binary. The release text says what an archive holds.
- **The README's ROM claims:** Level II v1.3 and all six character generators are built in, and
  the other seven ROMs are in a checkout. It said all eight were built in.
- **Every crate README's dependency list matches the manifests,** the phones' included. Their
  tables name the public items they had left out.
- **The README links the schematics repository.**
- **The version is 0.2.0** in the workspace, both bridge crates and both apps.

**Not done as the cards had it**

- **Left to the owner:**
  - a guard against narrowing a release build's ABIs;
  - a generated list of third-party crate licences;
  - a `/trs80.png` pattern in `.gitignore`.
- **`WORKERS` and `ROUNDS` are not test switches.** No test reads either variable; `ROUNDS` is
  the chat's limit on calls.
- **Help text keeps what it needs:** `mcp`'s "not optional" note stays in the help, the
  server's instructions and the README, as the card said.
- **The Input tab is not generated from the hotkey list.** Its rows say what a key means, and a
  test holds the two together.
- **Found already done:**
  - the install scripts' variables (C5.15);
  - `SECURITY.md`, `CONTRIBUTING.md` and this file.

**To check:**
- **On GitHub, once pushed:**
  - the New issue page offers the two forms;
  - a `v0.2.0` release's archives hold `NOTICE.md`.
- **The schematics link:** it is the local clone's remote. Whether that repository is public was
  not checked.
- **Both phones:** Settings' About says 0.2.0.
- **The phones' build numbers** (`versionCode`, `CURRENT_PROJECT_VERSION`) are still 1. A store
  needs each upload's to be higher than the last.

### Left for later

Every item of the sweep landed, or is listed here with the reason it waits:

- **DC-40:** retiring two write-only snapshot fields waits for a `SNAPSHOT_VERSION` bump that
  something else forces. Removing them on their own would make saved states unreadable.
- **INC-63:** a separate iOS debug bundle id would orphan the documents of existing debug
  installs. The owner's decision.
- **REV-11:** signing and notarising the release binaries needs certificates.
- **SEC-43, its metadata half:** Gradle's dependency verification file, generated on one OS,
  breaks builds on the others, and Dependabot cannot update it. The owner's decision.
- **STR-54:** the desktop crate first needs `fetch`'s request model split from its runner.
- **PF-46, its tape half:** SYSTEM and BASIC tapes built from memory need a request field to say
  which a save means.
- **Moved to the Lectern rework:**
  - UI-38: the debugger and the media library docked rather than floating;
  - UI-71: a tablet layout with the source and the screen side by side;
  - DUP-20: the phones' chat settings on the shared controller.
