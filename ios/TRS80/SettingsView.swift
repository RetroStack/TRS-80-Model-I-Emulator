import SwiftUI

/// Settings' pages, in the order the list shows them, and where each page's settings act. Only the
/// machine's wait for Apply, since a Model I sizes its memory once at power-on; the chat's wait
/// for Save, which checks a key before it is kept; the rest are this app's own and act at once.
enum SettingsPage: String, CaseIterable, Identifiable, Hashable {
    case general, machine, display, controls, chat, about
    var id: String { rawValue }

    var title: String {
        switch self {
        case .general: String(localized: "General")
        case .machine: String(localized: "Machine")
        case .display: String(localized: "Display")
        case .controls: String(localized: "Controls")
        case .chat: String(localized: "Chat")
        case .about: String(localized: "About")
        }
    }

    /// Where the page's settings act: nil for About, which has none.
    var scope: String? {
        switch self {
        case .general, .display, .controls: String(localized: "These take effect at once.")
        case .machine: String(localized: "These take effect at Apply and Restart: the machine powers off and on.")
        case .chat: String(localized: "These take effect at Save, once a key has been checked.")
        case .about: nil
        }
    }

    /// Whether this page's changes wait for Apply and Restart.
    var staged: Bool { self == .machine }
}

/// Settings, which replaces the old setup sheet: the list of pages beside the page picked where
/// there is room, as on an iPad, and on an iPhone a list that a page is pushed onto.
///
/// Opened on a page, it shows that page: a lamp opens the Machine page, Pad the Controls page and
/// the chat's gear the Chat page. Leaving the Machine page, or closing Settings, while it has
/// changes waiting asks first, as the desktop's Settings window does.
struct SettingsView<Page: View>: View {
    /// The page it opens on; nil opens on General beside the list, or on the list alone.
    let opening: SettingsPage?
    /// Whether the Machine page has changes waiting for Apply.
    let dirty: Bool
    @ViewBuilder var content: (SettingsPage) -> Page

    @Environment(\.dismiss) private var dismiss
    @State private var page = SettingsPage.general
    @State private var path: [SettingsPage] = []
    @State private var asking: Leaving?

    /// What waits on the question about the Machine page's changes.
    private enum Leaving: Equatable {
        case page(SettingsPage), back, close
    }

    /// Where the list and the page go side by side: a phone on its side, and an iPad's sheet.
    static var twoColumns: CGFloat { 600 }

    var body: some View {
        GeometryReader { geometry in
            if geometry.size.width >= Self.twoColumns { columns } else { stack }
        }
        .onAppear {
            page = opening ?? .general
            path = opening.map { [$0] } ?? []
        }
        // A swipe down would throw the Machine page's changes away: Done asks instead.
        .interactiveDismissDisabled(dirty)
        .modifier(PageSized())
        .confirmationDialog(
            "Discard the changes to this machine?",
            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
            titleVisibility: .visible
        ) {
            Button("Discard", role: .destructive) { leave() }
            Button("Keep editing", role: .cancel) { asking = nil }
        } message: {
            Text("They have not been applied, so the machine is as it was.")
        }
    }

    /// The list and the page side by side.
    private var columns: some View {
        NavigationStack {
            HStack(spacing: 0) {
                PageList(page: page) { next in if next != page { go(.page(next)) } }
                    .frame(width: 200)
                Divider()
                content(page)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .navigationTitle(page.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { done }
        }
    }

    /// The list, with the page pushed onto it.
    private var stack: some View {
        NavigationStack(path: $path) {
            List(SettingsPage.allCases) { p in
                NavigationLink(p.title, value: p)
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { done }
            .navigationDestination(for: SettingsPage.self) { p in
                content(p)
                    .navigationTitle(p.title)
                    .navigationBarTitleDisplayMode(.inline)
                    // Back would leave the changes behind unasked.
                    .navigationBarBackButtonHidden(p.staged && dirty)
                    .toolbar {
                        if p.staged && dirty {
                            ToolbarItem(placement: .topBarLeading) {
                                Button("Settings") { go(.back) }
                            }
                        }
                        done
                    }
            }
        }
    }

    private var done: some ToolbarContent {
        ToolbarItem(placement: .confirmationAction) {
            Button("Done") { go(.close) }
        }
    }

    /// Goes where it was asked, asking first while the Machine page has changes waiting.
    private func go(_ to: Leaving) {
        // Only the Machine page reports changes, and only while it is shown.
        asking = to
        if !dirty { leave() }
    }

    private func leave() {
        switch asking {
        case .page(let next)?: page = next
        case .back?: path.removeLast()
        case .close?: dismiss()
        case nil: break
        }
        asking = nil
    }
}

/// The pages beside the page shown, the one shown tinted with the accent. Drawn rather than a
/// sidebar list, whose rows and margins left About below the edge of a phone on its side.
private struct PageList: View {
    let page: SettingsPage
    let pick: (SettingsPage) -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 2) {
                ForEach(SettingsPage.allCases) { p in
                    Button { pick(p) } label: {
                        Text(p.title)
                            .foregroundStyle(p == page ? Palette.accent : Color.primary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 9)
                            .background(
                                p == page ? Palette.accent.opacity(0.14) : Color.clear,
                                in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(p == page ? .isSelected : [])
                }
            }
            .padding(10)
        }
    }
}

/// An iPad's sheet the size of a page, where the list and the page fit side by side: the default
/// form sheet is too narrow for both. Before iOS 18 the sheet keeps its size and stacks them.
private struct PageSized: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) { content.presentationSizing(.page) } else { content }
    }
}

/// Where a page's settings act, as the first group's header says it.
struct ScopeLine: View {
    let page: SettingsPage
    var body: some View {
        if let scope = page.scope { Text(scope).textCase(nil) }
    }
}

/// The ⓘ beside a row's title: a tap shows what the row does, in a popover titled by the row,
/// a popover on an iPhone too rather than a sheet. Drawn, as the app's icons are.
struct InfoButton: View {
    let about: String
    let text: String
    @State private var shown = false

    var body: some View {
        Button { shown = true } label: {
            Circle().strokeBorder(.secondary, lineWidth: 1.2)
                .overlay(Text("i").font(.caption2.weight(.semibold)).foregroundStyle(.secondary))
                .frame(width: 18, height: 18)
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(String(localized: "About \(about)"))
        .popover(isPresented: $shown) {
            VStack(alignment: .leading, spacing: 6) {
                Text(about).font(.headline)
                Text(text).font(.callout).fixedSize(horizontal: false, vertical: true)
            }
            .padding()
            .frame(idealWidth: 300)
            .presentationCompactAdaptation(.popover)
        }
    }
}

/// A row: its title, its ⓘ when it has anything to say, and its control. A change waiting for
/// Apply is a dot before the title, read out as "Changed".
struct InfoRow<Control: View>: View {
    let title: String
    let info: String
    var changed = false
    @ViewBuilder var control: () -> Control

    var body: some View {
        HStack(spacing: 6) {
            if changed {
                Circle().fill(Palette.warn).frame(width: 7, height: 7)
                    .accessibilityLabel(String(localized: "Changed"))
            }
            Text(title)
            if !info.isEmpty { InfoButton(about: title, text: info) }
            Spacer(minLength: 8)
            control()
        }
    }
}

/// A switch named by its row, with the row's ⓘ.
struct InfoToggle: View {
    let title: String
    let info: String
    @Binding var isOn: Bool
    var changed = false

    var body: some View {
        InfoRow(title: title, info: info, changed: changed) {
            Toggle(title, isOn: $isOn).labelsHidden()
        }
    }
}

/// General: what is this app's own and not the machine's.
struct GeneralPage: View {
    /// The same switch as the speaker lamp, which was the only one.
    @Binding var sound: Bool

    var body: some View {
        Form {
            Section {
                InfoToggle(
                    title: String(localized: "Sound"),
                    info: String(localized: "What the cassette port plays, through the speaker. The speaker lamp on the status bar switches it too."),
                    isOn: $sound
                )
            } header: { ScopeLine(page: .general) }
        }
        .formStyle(.grouped)
    }
}

/// Display: how the picture is drawn, and the chrome around it. None of it touches the machine.
struct DisplayPage: View {
    @Binding var look: Look
    /// The buttons that put the toolbar and the status bar away, on the left rather than the right.
    @Binding var railLeft: Bool
    /// How see-through the drawn keyboard is, in percent.
    @Binding var keyboardTransparency: Int

    var body: some View {
        Form {
            Section {
                InfoToggle(
                    title: String(localized: "Green Phosphor"),
                    info: String(localized: "For anyone who had a monitor rather than a television."),
                    isOn: $look.green
                )
                InfoToggle(
                    title: String(localized: "Scanline Gaps"),
                    info: String(localized: "A softening between scans, half a dot tall, as a television showed them."),
                    isOn: $look.scanlines
                )
                // Either edge, for either hand.
                InfoRow(
                    title: String(localized: "Collapse Buttons"),
                    info: String(localized: "Which side of the screen holds the buttons that put the toolbar and the status bar away and bring them back.")
                ) {
                    Picker(String(localized: "Collapse Buttons"), selection: $railLeft) {
                        Text("Left").tag(true)
                        Text("Right").tag(false)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                }
                // Opaque unless asked otherwise, and never past half: the keyboard hovers over the
                // screen, and a little of the screen through it can help, where much more loses
                // the caps.
                VStack(alignment: .leading, spacing: 4) {
                    InfoRow(
                        title: String(localized: "Keyboard Transparency"),
                        info: String(localized: "How much of the screen shows through the drawn keyboard where it hovers over it, up to half.")
                    ) {
                        Text("\(keyboardTransparency)%").foregroundStyle(.secondary).monospacedDigit()
                    }
                    Slider(
                        value: Binding(get: { Double(keyboardTransparency) }, set: { keyboardTransparency = Int($0.rounded()) }),
                        in: 0...50,
                        step: 5
                    )
                    .accessibilityLabel(String(localized: "Keyboard Transparency"))
                    .accessibilityValue("\(keyboardTransparency)%")
                }
            } header: { ScopeLine(page: .display) }
        }
        .formStyle(.grouped)
    }
}
