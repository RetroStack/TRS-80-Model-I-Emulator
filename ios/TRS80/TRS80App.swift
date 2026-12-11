import SwiftUI

@main
struct TRS80App: App {
    @State private var machine: Machine?
    @State private var audio: Audio?
    @State private var failure: String?
    /// Whether `start` has run at all, so the failure view is not shown for the frame
    /// before it does. Without it every launch flashes "the machine would not start".
    @State private var tried = false

    var body: some Scene {
        WindowGroup {
            if let machine, let audio {
                ContentView(machine: machine, audio: audio)
                    // Lectern's one accent, for every control that takes the tint.
                    .tint(Palette.accent)
                    // The machine's thread and the audio graph are torn down in order:
                    // the engine first, because its render block calls into the same
                    // handle, and only then the machine itself.
                    .onDisappear {
                        audio.stop()
                        machine.close()
                    }
            } else if tried {
                // Start again at once: the saved machine is already gone, so this is a 16K
                // machine. It said to open the app again, which meant a force-quit.
                StartupFailure(reason: failure) {
                    failure = nil
                    tried = false
                }
            } else {
                // One frame, at most: the machine starts in a few milliseconds and the
                // ROM's own boot is what takes time after that.
                Color(.systemBackground)
                    .ignoresSafeArea()
                    .task { start() }
            }
        }
        // The menu bar, where the system shows one: the desktop's menus and their ⌘ keys.
        .commands { MachineCommands() }
    }

    private func start() {
        guard machine == nil else { return }
        defer { tried = true }
        let look = Look.saved(in: .standard)
        let config = UserDefaults.standard.string(forKey: Stored.config) ?? ""
        guard let started = Machine(config: config, look: look) else {
            // A saved machine that this build refuses — because a preset was renamed, or
            // the configuration was written by a newer version — must not be a permanent
            // brick. Say so, drop it, and come back as a plain 16K machine next launch.
            failure = Native.lastError ?? "the machine would not start"
            UserDefaults.standard.removeObject(forKey: Stored.config)
            return
        }
        // The game pad as it was left. Rust puts right anything in it that no longer makes
        // sense, and says what it changed.
        if let saved = UserDefaults.standard.string(forKey: Stored.pad) {
            let fixed = started.setPad(saved)
            if !fixed.isEmpty {
                let notes = fixed.split(separator: "\n").joined(separator: "; ")
                started.say("the saved game pad was put right: \(notes)")
            }
        }
        machine = started
        audio = Audio(machine: started)
    }
}

/// What is shown if the machine cannot be started at all.
///
/// Not a blank screen and not a crash. The reason is the emulator's own sentence, and the
/// saved machine has already been dropped — so relaunching gives a working 16K machine
/// rather than the same failure for ever.
struct StartupFailure: View {
    let reason: String?
    var onStart: () -> Void = {}

    /// The reason without the headline in front of it, which the library's sentence repeats:
    /// "The machine would not start" sat over "the machine would not start: …".
    static func detail(_ reason: String) -> String {
        let head = "the machine would not start: "
        return reason.lowercased().hasPrefix(head) ? String(reason.dropFirst(head.count)) : reason
    }

    /// Which build this is, for a report: the version and the build number.
    static func version(_ info: [String: Any]) -> String {
        let short = info["CFBundleShortVersionString"] as? String ?? "?"
        let build = info["CFBundleVersion"] as? String ?? "?"
        return "TRS-80 \(short) (\(build))"
    }

    var body: some View {
        VStack(spacing: 12) {
            IconShape(icon: .power)
                .frame(width: 48, height: 48)
                .foregroundStyle(.secondary)
            Text("The machine would not start")
                .font(.headline)
            if let reason {
                Text(Self.detail(reason))
                    .font(.readout)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            Text("The saved machine has been cleared.")
                .font(.caption)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            Button("Start a 16K machine", action: onStart)
                .buttonStyle(.borderedProminent)
            Text(Self.version(Bundle.main.infoDictionary ?? [:]))
                .font(.caption2)
                .foregroundStyle(.secondary)
                .textSelection(.enabled)
        }
        .padding(32)
    }
}
