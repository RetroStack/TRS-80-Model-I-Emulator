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

/// What Copy Diagnostics puts on the clipboard: the app's lines under their own heading, then the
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

/// Which engine this is: its name and build lines, the copyright lines, and where to report.
struct About {
    let name: String
    let engine: [String]
    let copyright: [String]
    let report: String
}

/// Settings' About page, as the desktop's About panel has it: the icon and the name, which build
/// this is, Licences, Copy Diagnostics and Report a Problem, and the copyright lines at its foot.
struct AboutPage: View {
    let machine: Machine
    @State private var said: String?
    @Environment(\.openURL) private var openURL
    private let app = thisApp()
    private let about = Machine.about()

    var body: some View {
        Form {
            Section {
                HStack(spacing: 16) {
                    AppIcon().frame(width: 64, height: 64)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(about.name).font(.title2.weight(.semibold))
                        Text(app.first ?? "").font(.callout)
                    }
                }
                .padding(.vertical, 4)
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(app.dropFirst()) + about.engine, id: \.self) { line in
                        Text(line).font(.caption).foregroundStyle(.secondary)
                    }
                }
                .textSelection(.enabled)
            }
            Section {
                NavigationLink("Licences") { Licences() }
                Button("Copy Diagnostics") { said = copyDiagnostics(machine: machine) }
                Button("Report a Problem") {
                    if let url = URL(string: about.report) { openURL(url) }
                }
                if let said {
                    Text(said).font(.caption).foregroundStyle(.secondary)
                }
            } footer: {
                Text(about.copyright.joined(separator: "\n"))
            }
        }
        .formStyle(.grouped)
    }

}

/// Copy Diagnostics: the app's lines and the engine's on the clipboard, and what to say of it.
func copyDiagnostics(machine: Machine) -> String {
    let text = diagnosticsText(app: thisApp(), engine: machine.diagnostics())
    UIPasteboard.general.string = text
    return "copied \(text.split(separator: "\n", omittingEmptySubsequences: false).count) lines: "
        + "the app, the engine and this machine"
}

/// The project's licence and `NOTICE.md`, as they are compiled in.
private struct Licences: View {
    private let all = Machine.licences()

    var body: some View {
        List {
            ForEach(all, id: \.title) { licence in
                Section(licence.title) {
                    Text(licence.text)
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                }
            }
        }
        .navigationTitle("Licences")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The app's own icon, as the home screen shows it: the bundle names the file it was built into.
private struct AppIcon: View {
    private static let image: UIImage? = {
        let icons = Bundle.main.infoDictionary?["CFBundleIcons"] as? [String: Any]
        let primary = icons?["CFBundlePrimaryIcon"] as? [String: Any]
        let files = primary?["CFBundleIconFiles"] as? [String] ?? []
        return files.last.flatMap { UIImage(named: $0) }
    }()

    var body: some View {
        if let image = Self.image {
            Image(uiImage: image).resizable().clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                .accessibilityHidden(true)
        }
    }
}
