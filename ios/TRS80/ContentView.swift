import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The emulator, assembled.
struct ContentView: View {
    let machine: Machine
    let audio: Audio

    @AppStorage(Stored.green) private var green = Look().green
    @AppStorage(Stored.scanlines) private var scanlines = Look().scanlines
    @AppStorage(Stored.sound) private var soundWanted = false
    /// The machine someone last chose, so the app comes back as they left it.
    @AppStorage(Stored.config) private var savedConfig = ""

    /// The frame clock's count, in an object so the editor's Screen tab can follow it without
    /// the editor being rebuilt every frame: see `FrameClock`.
    @State private var clock = FrameClock()
    @State private var sheet: Sheet?
    /// Whether the keyboard was left out (1) or put away (2); 0 until it is first chosen, when
    /// the height of the column decides: on a phone on its side it left the picture 28 pt tall.
    @AppStorage(Stored.keyboard) private var keyboardChoice = 0
    /// Whether the first-run tip has been dismissed: shown on the first launch, then never again.
    @AppStorage(Stored.tipSeen) private var tipSeen = false
    /// Whether the toolbar and the status bar are put away, and which side their buttons are on.
    @AppStorage(Stored.barsHidden) private var barsHidden = false
    /// How see-through the drawn keyboard is, in percent: 0 to 50, opaque by default.
    @AppStorage(Stored.keyboardTransparency) private var keyboardTransparency = 0
    /// The screen box's height, and the keyboard's over it, measured: where the keyboard begins.
    @State private var boxHeight = 400.0
    @State private var keyboardTall = 0.0
    /// How far the screen reaches past the safe area at each side: what the keys keep clear of.
    @State private var screenInsets = EdgeInsets()
    /// The height the machine's column was given, measured.
    @State private var columnHeight = 800.0
    @State private var columnWidth = 800.0

    private var keyboardShown: Bool {
        keyboardChoice == 0 ? startsWithKeyboard(column: columnHeight) : keyboardChoice == 1
    }
    /// Held here rather than inside `KeyboardView`, so the game pad can clear it too — see
    /// `ShiftLatch`. `@State` on a reference type keeps one instance across redraws.
    @State private var shift: ShiftLatch
    /// The pad as the machine has it. Stored in Rust, which repairs anything a preference
    /// store hands back that no longer makes sense, so this is always usable.
    @State private var pad = Pad.of("{}")
    @State private var files: [URL] = []
    @State private var details: [String: Any] = [:]
    @State private var picking = false
    /// Out here rather than in the editor, which is built afresh each time it opens.
    @State private var editor: EditorModel
    /// Out here for the editor's reason. Its requests run in tasks of their own, so one in
    /// flight when the sheet closes is still answered.
    @State private var store: StoreModel
    /// The editor's chat, out here for the store's reason: an answer still coming when the editor
    /// closes is carried.
    @State private var chat: ChatModel
    @State private var mediaTab = MediaTab.library
    /// A screenshot just taken, offered to another app through the share sheet.
    @State private var shot: SharedFile?
    /// Whether the recent messages are open, from a tap on the status bar's message.
    @State private var messagesOpen = false
    @State private var editorOpen = false
    /// The lamp whose row the Machine page opens at, when a lamp opened it.
    @State private var setupLamp: Lamp?
    /// The page Settings opens on: nil for its list, or General beside it.
    @State private var settingsOpening: SettingsPage?
    /// Whether the Machine page has changes waiting for Apply, so leaving it asks first.
    @State private var machineDirty = false
    /// The inspector's pane, nil while it is closed.
    @State private var inspector: InspectorPane?
    /// The whole window's size, for whether the inspector goes beside the screen.
    @State private var sceneSize: CGSize = .zero
    @Environment(\.horizontalSizeClass) private var widthClass
    @Environment(\.openURL) private var openURL
    /// A hardware keyboard and any game controller, while the screen has them: see `HardwareInput`.
    @State private var hardware: HardwareInput

    /// Whether the app has left, so it is put away once a departure: `.inactive` and then
    /// `.background` each did it, and coming back passed through `.inactive` and did it again.
    @State private var departure = Departure()

    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// Written out rather than left to the memberwise one, because `shift` has to be built
    /// from `machine` and `@State` cannot see another property's value in a default.
    init(machine: Machine, audio: Audio) {
        self.machine = machine
        self.audio = audio
        _shift = State(initialValue: ShiftLatch(machine: machine))
        _hardware = State(initialValue: HardwareInput(machine: machine))
        _pad = State(initialValue: Pad.of(machine.padJSON()))
        _store = State(initialValue: StoreModel(machine: machine))
        let editor = EditorModel()
        _editor = State(initialValue: editor)
        _chat = State(initialValue: ChatModel(machine: machine, editor: editor))
    }

    private enum Sheet: String, Identifiable {
        case settings, keys
        var id: String { rawValue }
    }

    private var disksDirty: Bool { Lamp.disksDirty(machine.lamps) }

    /// Whether the inspector is a sheet over the screen, as on an iPhone, rather than a column
    /// beside it, as on an iPad: SwiftUI's `.inspector` decides by the width's size class.
    private var inspectorOver: Bool { widthClass != .regular }

    /// Whether the screen has the hardware keyboard and the controllers: nothing is over it.
    /// Every sheet and the editor have text fields of their own.
    private var keysActive: Bool {
        sheet == nil && (inspector == nil || !inspectorOver) && !editorOpen && !messagesOpen
            && shot == nil && !picking
    }

    /// Whether there is a quick save to load: Load waits for one.
    @State private var quickSaved: Bool? = nil
    private var hasQuickSave: Bool {
        quickSaved ?? FileManager.default.fileExists(
            atPath: machine.root.appendingPathComponent(Machine.quickSlot).path)
    }

    /// Whether the inspector goes in a column of its own beside the screen: on an iPhone on its
    /// side, where the picture keeps most of its size with it there. At regular width SwiftUI's
    /// `.inspector` puts it beside the screen itself. Worked out from the window less the bars and
    /// near enough: the picture is fitted by its height there.
    private var inspectorInColumn: Bool {
        widthClass == .compact && inspectorBeside(
            boxW: sceneSize.width, boxH: sceneSize.height - 60 - 32, column: inspectorColumn
        )
    }

    var body: some View {
        ZStack {
            HStack(spacing: 0) {
            machineColumn
                // The size the screen offers and no more, whatever is in it. The toolbar can be wider
                // than a phone on its side, and the column reaches down under the system keyboard.
                // A ZStack lays every child out again at its own size, which is its largest child's:
                // the drawn keyboard would be stretched past the screen's edges, and while the
                // source is typed in the editor would be pushed up off the top of the screen.
                .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
                // Out of VoiceOver's reach while the editor is over it, as it is out of a finger's.
                .accessibilityHidden(editorOpen)
            if inspectorInColumn, inspector != nil {
                Divider()
                inspectorView
                    .frame(width: inspectorColumn)
                    .accessibilityHidden(editorOpen)
            }
            }
            .onGeometryChange(for: CGSize.self) { $0.size } action: { sceneSize = $0 }
            // Drawn over the machine rather than presented as a sheet or a cover: see
            // `EditorDrawer` for why.
            if editorOpen {
                EditorDrawer(open: $editorOpen) {
                    EditorView(
                        machine: machine,
                        model: editor,
                        chat: chat,
                        paused: machine.status.paused,
                        pausedAt: machine.status.paused ? machine.status.pc : nil,
                        pausedCycles: machine.status.paused ? machine.status.cycles : nil,
                        clock: clock
                    )
                }
                // Kept above the machine while it slides away, rather than dropped under it.
                .zIndex(1)
                .transition(reduceMotion ? .opacity : .move(edge: .bottom))
            }
        }
        .animation(.smooth(duration: 0.3), value: editorOpen)
        // The menu bar's commands act on this screen.
        .focusedSceneValue(\.commandCenter, commandCenter)
        // The chat's gear, and a question to an Ollama not yet confirmed, open Settings' Chat page
        // over the editor; closing it goes back to the editor.
        .onAppear { chat.showSettings = { openSettings(.chat) } }
        // The frame clock. Sixty times a second is matched to the display rather than to
        // the machine: the emulator's own pacing is Rust's business, and looking faster
        // than the panel refreshes buys nothing.
        .task {
            while !Task.isCancelled {
                if machine.poll() { clock.generation &+= 1 }
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
        // An open sheet's panel details, read again a few times a second, paused or not: the
        // sheets refresh after their own actions, but not after a write the machine makes, a
        // Write from the toolbar or the lifecycle's flush.
        .task(id: "\(sheet?.rawValue ?? "")/\(inspector?.rawValue ?? "")") {
            guard sheet != nil || inspector != nil else { return }
            while !Task.isCancelled {
                details = machine.details()
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
        .onChange(of: phase) { _, next in background(next) }
        // Every key let go at once, on the way to the background or by a state loaded.
        .onChange(of: machine.released) { _, _ in shift.reset() }
        // Each new message is read out, as the bar shows it: nothing announced them, so a
        // VoiceOver user heard nothing of a load that failed.
        // Every return to the app leaves it paused; VoiceOver says so, as the chip shows it.
        .onChange(of: machine.status.paused) { _, paused in
            if paused { UIAccessibility.post(notification: .announcement, argument: pausedSays) }
        }
        .onChange(of: machine.message) { _, said in
            if let said { UIAccessibility.post(notification: .announcement, argument: said.shown) }
        }
        // The lowercase modification changes what a typed letter presses.
        .onChange(of: savedConfig) { _, _ in hardware.machineChanged() }
        .onChange(of: green) { _, _ in applyLook() }
        .onChange(of: scanlines) { _, _ in applyLook() }
        .onChange(of: editorOpen) { _, _ in
            // VoiceOver into the editor as it opens and back to the machine as it closes, once the
            // slide is over and there is something there to find.
            Task {
                try? await Task.sleep(for: .milliseconds(400))
                UIAccessibility.post(notification: .screenChanged, argument: nil)
            }
        }
        // The inspector: beside the machine on an iPad, a sheet that leaves the screen in sight
        // at half height on an iPhone.
        .inspector(isPresented: Binding(
            get: { inspector != nil && !inspectorInColumn },
            set: { if !$0 { inspector = nil } }
        )) {
            inspectorView
            .inspectorColumnWidth(min: 300, ideal: 330, max: 440)
            .presentationDetents([.medium, .large])
        }
        // The chat's settings, closed with Settings: nothing typed in them is kept.
        .sheet(item: $sheet, onDismiss: { if chat.settings.form != nil { chat.close() } }) { which in
            VStack(spacing: 0) {
            // A failure raised while the sheet is open, which would otherwise land on the
            // status bar the sheet covers.
            SheetFailure(machine: machine)
            switch which {
            case .settings:
                let fromPad = settingsOpening == .controls
                SettingsView(opening: settingsOpening, dirty: machineDirty) { page in
                    settingsPage(page)
                }
                // From Pad, at half height and see-through, with the pad still answering: the
                // full sheet covered the pad its sliders preview.
                .presentationDetents(fromPad ? [.medium, .large] : [.large])
                .presentationBackground(
                    fromPad ? AnyShapeStyle(.ultraThinMaterial) : AnyShapeStyle(Color(.systemGroupedBackground)))
                .presentationBackgroundInteraction(fromPad ? .enabled(upThrough: .medium) : .automatic)

            case .keys:
                KeyboardReference()
            }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.data]) { result in
            switch result {
            case .success(let url):
                if copyIntoLibrary(url, machine: machine) != nil {
                    files = library(in: machine.root)
                }
            case .failure(let error):
                machine.fail(error.localizedDescription)
            }
        }
        // A file opened from Files, or shared from another app.
        .onOpenURL { url in open(url) }
        .sheet(item: $shot) { file in ShareSheet(items: [file.url]) }
        .sheet(isPresented: $messagesOpen) {
            MessagesSheet(history: machine.history).presentationDetents([.medium, .large])
        }
        .task {
            files = library(in: machine.root)
            refreshPanels()
            if soundWanted { audio.start() }
            hardware.onShortcut = { run($0) }
        }
    }

    /// The machine: the toolbar, the screen, the drawn keyboard and the status bar.
    /// The inspector and the pane it shows, wherever it is: SwiftUI's `.inspector` or the column.
    private var inspectorView: some View {
        VStack(spacing: 0) {
            if inspectorOver { SheetFailure(machine: machine) }
            Inspector(
                pane: Binding(get: { inspector ?? .media }, set: { inspect($0) }),
                onClose: { inspector = nil }
            ) { pane in
                inspectorPane(pane)
            }
        }
    }

    private var machineColumn: some View {
        VStack(spacing: 0) {
            if !barsHidden { toolbar; BarRule() }

            screenBox

            if !barsHidden { BarRule(); statusBar }
        }
        .ignoresSafeArea(.keyboard)
        // A one-line status bar sits on the bottom edge beside the home indicator; the screen box
        // above it gains the strip. Its width is the column's, so the bar's own rule decides.
        .ignoresSafeArea(.container, edges: columnReach(barsHidden: barsHidden, barOnOneLine: statusOnOneLine(width: columnWidth)))
        // In full view the home indicator fades, and the first upward swipe from the bottom edge
        // goes to the keyboard, as in a game: SPACE sits on that edge. Not while the editor is
        // over the machine, which defers the top edge for its own reasons.
        .persistentSystemOverlays(barsHidden && !editorOpen ? .hidden : .automatic)
        .defersSystemGestures(on: barsHidden && !editorOpen ? .bottom : [])
        // Holds the hardware keyboard's focus while nothing is over the screen. Typing on an
        // iPad's keyboard did nothing.
        .background(KeyCatcher(input: hardware, active: keysActive).allowsHitTesting(false))
        .background(Color(.systemBackground))
        .onGeometryChange(for: CGSize.self) { $0.size } action: {
            columnHeight = $0.height
            columnWidth = $0.width
        }
    }

    private var toolbar: some View {
            ToolbarView(
                paused: machine.status.paused,
                speed: machine.status.speed,
                disksDirty: disksDirty,
                quickSaved: hasQuickSave,
                keyboardShown: keyboardShown,
                padOn: pad.on,
                onPower: { machine.reset(hard: true) },
                onReset: { machine.reset(hard: false) },
                onPlayPause: {
                    machine.status.paused ? machine.resume() : machine.pause()
                },
                onSpeed: { machine.setSpeed($0) },
                onMedia: { inspect(.media, toggle: true) },
                onSaveState: { if machine.saveState(Machine.quickSlot) { quickSaved = true } },
                onLoadState: { machine.loadState(Machine.quickSlot) },
                onWriteDisks: {
                    machine.flushDisks()
                    refreshPanels()
                },
                // Offered straight to another app: in the app's own folder the picture could
                // only be found by browsing it in Files.
                onScreenshot: { shot = machine.screenshot().map(SharedFile.init) },
                onKeyboard: { keyboardChoice = keyboardShown ? 2 : 1 },
                onPad: { openSettings(.controls) },
                onEditor: { editorOpen = true },
                onDebug: { inspect(.debugger, toggle: true) },
                onSettings: { openSettings(nil) },
                commands: commandCenter
            )
    }

    /// The screen, and what floats over it: the pad, the paused chip, the first-run tip, and the
    /// status bar's message while the bar is away.
    private var screenBox: some View {
            ZStack(alignment: .topTrailing) {
                // The keyboard hovers over the bottom of the screen rather than shrinking it, and
                // the row the cursor is on is lifted above it whenever it covers that row.
                ScreenView(
                    machine: machine,
                    generation: clock.generation,
                    keyboardTop: keyboardShown && keyboardTall > 0 ? boxHeight - keyboardTall : nil,
                    // Asked of the machine only while the keyboard is out.
                    cursorRow: keyboardShown ? machine.cursorRow() : nil,
                    corner: CGSize(width: fullViewCorner + screenInsets.leading, height: fullViewCorner)
                )
                    // To the phone's edges, past the safe area: the grey beside the Dynamic Island
                    // was the window's white, and in full view a strip under the keyboard.
                    .ignoresSafeArea(.container, edges: screenReach(barsHidden: barsHidden))
                    // Measured as drawn, past the safe area: the keyboard reaches the same bottom,
                    // so where it begins is right in the picture's own points. The insets are how
                    // far it reaches past the sides, which the keys keep clear of.
                    .onGeometryChange(for: Double.self) { $0.size.height } action: { boxHeight = $0 }
                    .onGeometryChange(for: EdgeInsets.self) { $0.safeAreaInsets } action: { screenInsets = $0 }
                    // A long press offers Paste: what was copied is typed into the machine at
                    // the ROM's pace. The bridge could always type, and nothing called it.
                    .contextMenu {
                        Button("Paste into the machine") {
                            if let text = UIPasteboard.general.string, !text.isEmpty {
                                machine.type(text)
                            } else {
                                machine.fail(String(localized: "nothing has been copied to paste"))
                            }
                        }
                    }
                // Over the screen and nothing else: a pad that covered the status bar would
                // hide the lamps, which are how you tell what the machine is doing.
                // Drawn afresh when every key is let go at once, so nothing is left drawn held.
                // Not while the keyboard is out, which it would be under.
                if !keyboardShown {
                    GamePadView(machine: machine, pad: pad, shift: shift)
                        .id(machine.released)
                        // Kept to the screen: on a short screen it spilled over the toolbar.
                        .clipped()
                }
                if machine.status.paused {
                    PausedChip { machine.resume() }
                }
                if keyboardShown {
                    KeyboardView(
                        machine: machine, shift: shift, box: boxHeight, width: columnWidth,
                        transparency: keyboardTransparency,
                        sides: screenInsets
                    )
                    .id(machine.released)
                    .onGeometryChange(for: Double.self) { $0.size.height } action: { keyboardTall = $0 }
                    .frame(maxHeight: .infinity, alignment: .bottom)
                    // Its case to the phone's edges and, in full view, its bottom row to the bottom
                    // edge, as the owner asked: a keyboard as wide as the phone, with no gap.
                    .ignoresSafeArea(.container, edges: screenReach(barsHidden: barsHidden))
                }
                if !tipSeen {
                    // Above the keyboard while it is out.
                    FirstRunTip { tipSeen = true }
                        .padding(.bottom, keyboardShown ? keyboardTall : 0)
                        .frame(maxHeight: .infinity, alignment: .bottom)
                }
                if barsHidden {
                    BarMessage(
                        message: machine.message,
                        undo: machine.undo != nil,
                        onUndo: { machine.undoLast() },
                        onMessage: openMessages
                    )
                    .frame(maxWidth: .infinity, alignment: .top)
                }
                // Last, so it is over the pad and the keyboard and its taps are its own.
                FullViewButton(
                    barsHidden: barsHidden,
                    waiting: machine.message != nil || machine.undo != nil,
                    failed: machine.message?.failed == true
                ) { barsHidden.toggle() }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // Not clipped: the screen and the keyboard reach past the box to the phone's edges.
            // The pad, which the clip was for, is clipped on its own.
            // The pad goes under the keyboard while it is out, and lets go of what it held: a
            // thumb on it as it went would otherwise hold its key down for ever.
            .onChange(of: keyboardShown) { _, out in if out { machine.padRelease() } }
    }

    /// The recent messages, from a tap on the bar's message or the chip that stands in for it.
    /// The sheet shows a failure in full, so the bar can let it go.
    private func openMessages() {
        messagesOpen = true
        if let shown = machine.message, shown.failed { machine.clearMessage(only: shown) }
    }

    private var statusBar: some View {
            StatusBarView(
                status: machine.status,
                lamps: machine.lamps,
                message: machine.message,
                undo: machine.undo?.what,
                onUndo: { machine.undoLast() },
                onMessage: openMessages,
                onLamp: tapped
            )
    }


    // MARK: - Actions

    /// Opens Settings on `page`: nil for its list. A lamp opens the Machine page at its row.
    private func openSettings(_ page: SettingsPage?, lamp: Lamp? = nil) {
        // One sheet at a time: the inspector goes where it is one.
        if inspectorOver { inspector = nil }
        setupLamp = lamp
        settingsOpening = page
        sheet = .settings
    }

    /// Opens the inspector on `pane`, with what it lists read fresh; with `toggle`, closes it if
    /// it shows that pane already, as the desktop's toolbar does.
    private func inspect(_ pane: InspectorPane, toggle: Bool = false) {
        if toggle && inspector == pane {
            inspector = nil
            return
        }
        refreshPanels()
        inspector = pane
    }

    /// What each of the inspector's panes holds.
    @ViewBuilder
    private func inspectorPane(_ pane: InspectorPane) -> some View {
        switch pane {
        case .media:
            MediaPane(
                machine: machine,
                files: files,
                details: details,
                store: store,
                tab: $mediaTab,
                onPick: { picking = true },
                onChanged: refreshPanels,
                // A switch changes the machine as Apply does, so it is kept as Apply's is.
                onSwitched: {
                    savedConfig = machine.configJSON()
                    refreshPanels()
                },
                onDone: { if inspectorOver { inspector = nil } }
            )
        case .storage:
            StoragePane(
                machine: machine,
                details: details,
                // On or off, by the speaker lamp or by this tile: one state.
                sound: Binding(get: { audio.on }, set: { setSound($0) }),
                disksDirty: disksDirty,
                onChanged: refreshPanels
            )
        case .debugger:
            DebuggerPane(machine: machine, paused: machine.status.paused)
        }
    }

    /// One of Settings' pages, with what it changes.
    @ViewBuilder
    private func settingsPage(_ page: SettingsPage) -> some View {
        switch page {
        case .general:
            // On or off, by the speaker lamp or by this switch: one state.
            GeneralPage(sound: Binding(get: { audio.on }, set: { setSound($0) }))
        case .machine:
            MachinePage(
                machine: machine,
                onApplied: {
                    savedConfig = machine.configJSON()
                    refreshPanels()
                },
                lamp: setupLamp,
                dirtyOut: $machineDirty
            )
        case .display:
            DisplayPage(
                look: Binding(
                    get: { Look(green: green, scanlines: scanlines) },
                    set: { green = $0.green; scanlines = $0.scanlines }
                ),
                keyboardTransparency: $keyboardTransparency
            )
        case .controls:
            ControlsPage(machine: machine, pad: $pad)
        case .chat:
            ChatPage(chat: chat)
        case .about:
            AboutPage(machine: machine)
        }
    }

    /// Sound on or off, remembered: the speaker lamp and Setup's switch both come here.
    private func setSound(_ on: Bool) {
        guard on != audio.on else { return }
        on ? audio.start() : audio.stop()
        soundWanted = audio.on
        if on && audio.on { machine.say(Audio.onNote) }
    }

    /// What the menus act on: the menu bar, the More menu and a hardware keyboard's keys.
    private var commandCenter: CommandCenter {
        let speed = machine.status.speed
        return CommandCenter(
            paused: machine.status.paused,
            enabled: { s in
                switch s {
                case .writeDisks: disksDirty
                case .quickLoad: hasQuickSave
                default: true
                }
            },
            ticked: { s in
                switch s {
                case .quarterSpeed: speed == 0.25
                case .authenticSpeed: speed == 1
                case .fourTimes: speed == 4
                case .maxSpeed: speed <= 0
                case .keyboard: keyboardShown
                case .pad: pad.on
                case .media: inspector == .media
                case .storage: inspector == .storage
                case .debugger: inspector == .debugger
                case .assembler: editorOpen
                default: false
                }
            },
            run: { run($0) }
        )
    }

    /// One command, from a menu or a key, doing what the toolbar's button does.
    private func run(_ command: Shortcut) {
        switch command {
        case .quarterSpeed: machine.setSpeed(0.25)
        case .authenticSpeed: machine.setSpeed(1)
        case .fourTimes: machine.setSpeed(4)
        case .maxSpeed: machine.setSpeed(0)
        case .reset: machine.reset(hard: false)
        case .powerCycle: machine.reset(hard: true)
        case .quickSave: if machine.saveState(Machine.quickSlot) { quickSaved = true }
        // The toolbar's Load waits for a save; the key says why it did nothing.
        case .quickLoad:
            if hasQuickSave {
                machine.loadState(Machine.quickSlot)
            } else {
                machine.fail(String(localized: "nothing has been saved to load yet: F6 saves"))
            }
        case .pauseResume: machine.status.paused ? machine.resume() : machine.pause()
        case .writeDisks:
            machine.flushDisks()
            refreshPanels()
        case .screenshot: shot = machine.screenshot().map(SharedFile.init)
        case .settings: openSettings(nil)
        case .keyboard: keyboardChoice = keyboardShown ? 2 : 1
        case .pad:
            var next = pad
            next.on.toggle()
            machine.setPad(next.json())
            let stored = machine.padJSON()
            pad = Pad.of(stored)
            UserDefaults.standard.set(stored, forKey: Stored.pad)
        case .media, .storage, .debugger:
            // One sheet at a time: Settings goes where the inspector is a sheet too.
            if inspectorOver { sheet = nil }
            inspect(command == .media ? .media : command == .storage ? .storage : .debugger, toggle: true)
        case .assembler: editorOpen.toggle()
        case .shortcuts:
            if inspectorOver { inspector = nil }
            sheet = .keys
        case .copyDiagnostics: machine.say(copyDiagnostics(machine: machine))
        case .report:
            if let url = URL(string: Machine.about().report) { openURL(url) }
        case .about: openSettings(.about)
        }
    }

    private func tapped(_ lamp: Lamp) {
        // The sound lamp *is* the switch, rather than a link to one. "Why can I not hear
        // anything" is the question this lamp exists to answer, and the answer being one
        // tap away on the thing you are already looking at beats a sheet to be found first.
        if lamp == .sound {
            setSound(!audio.on)
            return
        }
        refreshPanels()
        if lamp.section == .storage {
            inspect(.storage)
        } else {
            openSettings(.machine, lamp: lamp)
        }
    }

    private func applyLook() {
        machine.setLook(Look(green: green, scanlines: scanlines))
        // The look changes the picture without the machine writing a byte of video RAM, so
        // nothing else would ask for a redraw. This is the mistake the desktop build made
        // and fixed: with the cache keyed on video RAM alone, both options were dead
        // exactly at a READY prompt — which is where someone stands when they try them.
        clock.generation &+= 1
    }

    private func refreshPanels() {
        details = machine.details()
        files = library(in: machine.root)
    }

    private func open(_ url: URL) {
        guard let name = copyIntoLibrary(url, machine: machine) else { return }
        // The host's table decides, as it does in the library. Anything it does not name is
        // tried as a program, as before.
        switch MediaKind.of(url.lastPathComponent, in: Machine.media)?.kind {
        case "disk": machine.insertDisk(0, name)
        case "tape": machine.insertTape(0, name)
        default:
            if let entry = machine.loadProgram(name) { machine.start(at: entry) }
        }
        refreshPanels()
    }

    /// The lifecycle, which is the whole of a mobile port's difficulty.
    ///
    /// * **Leaving pauses the machine.** iOS suspends a backgrounded app within seconds and
    ///   terminates one that keeps a core busy; a game found paused is better than a game
    ///   found dead, and a phone in a pocket stops draining.
    /// * **Leaving writes the disks back.** The process can be terminated without warning,
    ///   and an unflushed disk is the one kind of data loss this emulator can cause. Doing
    ///   it at `deinit` would be too late — that is not guaranteed to run.
    /// * **Leaving releases every key.** Otherwise the machine comes back repeating one,
    ///   which looks exactly like a hang.
    /// * **Coming back does not resume the machine.** Returning to one that has already
    ///   moved on is worse than returning to a paused one with a visible Run button, and
    ///   the toolbar is right there. Sound does come back, because that is a setting rather
    ///   than a state.
    private func background(_ next: ScenePhase) {
        switch next {
        case .active:
            departure.back()
            if soundWanted { audio.start() }
        case .inactive, .background:
            guard departure.leaving() else { return }
            // The pad's own release first, which posts the key-ups for what it holds; then
            // every plane at once.
            machine.padRelease()
            machine.releaseAll()
            machine.flushDisks(quiet: true)
            machine.pause()
            audio.stop()
        @unknown default:
            break
        }
    }
}

/// Whether the app is away: true from the first step out until it is active again, so leaving
/// is done once however many phases it passes through on the way out and back.
struct Departure {
    private(set) var away = false

    /// The app is on its way out: true the first time, when there is something to do.
    mutating func leaving() -> Bool {
        defer { away = true }
        return !away
    }

    /// The app is in front again.
    mutating func back() {
        away = false
    }
}

/// A file handed to the share sheet.
struct SharedFile: Identifiable {
    let url: URL
    var id: URL { url }
}

/// The system's share sheet, for a file the person may want somewhere else.
struct ShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
