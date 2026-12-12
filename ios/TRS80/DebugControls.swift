import SwiftUI

/// The debugger's controls, in one order and under one set of names for every place they appear:
/// the debug sheet and the editor's strip. The sheet offered Step, Run, Pause and At PC with no
/// Over; the strip Continue, Pause, Step, Over and Show PC. The names are the desktop's, and the
/// action that lets the machine run on is Resume, as on the toolbar.
enum DebugControl: CaseIterable {
    case resume, pause, step, over, atPC

    var caption: String {
        switch self {
        case .resume: "Resume"
        case .pause: "Pause"
        case .step: "Step"
        case .over: "Over"
        case .atPC: "At PC"
        }
    }

    var icon: Icon {
        switch self {
        case .resume: .play
        case .pause: .pause
        case .step: .step
        case .over: .over
        case .atPC: .atPC
        }
    }

    /// Whether it could do anything. Step and Over wait for a stopped machine: stepping a running
    /// one stops it wherever it happens to be, which is Pause's job. At PC waits for `atPC`.
    func enabled(paused: Bool, atPC: Bool) -> Bool {
        switch self {
        case .resume, .step, .over: paused
        case .pause: !paused
        case .atPC: atPC
        }
    }
}

/// The five, drawn as the toolbar's buttons, or `compact` as icons alone, with their names as
/// their tooltips, for a row that has to fit a phone on its side. `onAtPC` is what At PC moves
/// where it is used.
struct DebugControls: View {
    let machine: Machine
    let paused: Bool
    let atPC: Bool
    var compact = false
    let onAtPC: () -> Void

    var body: some View {
        ForEach(DebugControl.allCases, id: \.self) { control in
            let enabled = control.enabled(paused: paused, atPC: atPC)
            if compact {
                IconOnlyButton(icon: control.icon, label: control.caption, enabled: enabled) { act(control) }
            } else {
                IconButton(icon: control.icon, caption: control.caption, enabled: enabled) { act(control) }
            }
        }
    }

    private func act(_ control: DebugControl) {
        switch control {
        case .resume: machine.resume()
        case .pause: machine.pause()
        case .step: machine.step()
        case .over: machine.stepOver()
        case .atPC: onAtPC()
        }
    }
}
