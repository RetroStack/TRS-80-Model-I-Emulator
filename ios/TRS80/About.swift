import SwiftUI
import UIKit

// Which build this is, and what a maintainer asks for first.
//
// Neither phone said which version it was, so a report could only say "the app", and nothing
// on either could be copied out at all. The engine's half (its version, commit, snapshot format
// and the machine's state) is built in Rust so both phones paste the same sections; this file
// adds what only iOS knows: the bundle, the system and the device.

/// The app's lines: the bundle's version and build, the system, and the device. Plain, for the
/// tests.
func appLines(version: String, build: String, system: String, systemVersion: String, model: String) -> [String] {
    [
        "app \(version) (build \(build))",
        "\(system) \(systemVersion)",
        model,
    ]
}

/// What Copy diagnostics puts on the clipboard: the app's lines under their own heading, then the
/// engine's sections as Rust wrote them. Nothing else: no key, no transcript, no source.
func diagnosticsText(app: [String], engine: String) -> String {
    let trimmed = engine.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
    return "## app\n" + app.joined(separator: "\n") + "\n\n" + trimmed + "\n"
}

/// The hardware's own name for itself, such as `iPhone16,2`: what tells one model from another
/// where `UIDevice.model` says only "iPhone".
private func hardwareModel() -> String {
    var info = utsname()
    uname(&info)
    return withUnsafeBytes(of: &info.machine) { raw in
        String(decoding: raw.prefix(while: { $0 != 0 }), as: UTF8.self)
    }
}

private func thisApp() -> [String] {
    let bundle = Bundle.main.infoDictionary ?? [:]
    return appLines(
        version: bundle["CFBundleShortVersionString"] as? String ?? "?",
        build: bundle["CFBundleVersion"] as? String ?? "?",
        system: UIDevice.current.systemName,
        systemVersion: UIDevice.current.systemVersion,
        model: hardwareModel()
    )
}

/// The foot of Setup: which build this is, and Copy diagnostics, which says it copied.
struct AboutSection: View {
    let machine: Machine
    @State private var said: String?
    private let app = thisApp()
    private let engine = Machine.about()

    var body: some View {
        Section("About") {
            ForEach(app + engine, id: \.self) { line in
                Text(line).font(.caption).foregroundStyle(.secondary)
            }
            Button("Copy diagnostics") {
                let text = diagnosticsText(app: app, engine: machine.diagnostics())
                UIPasteboard.general.string = text
                said = "copied \(text.split(separator: "\n", omittingEmptySubsequences: false).count) lines: "
                    + "the app, the engine and this machine"
            }
            if let said {
                Text(said).font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}
