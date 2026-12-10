import SwiftUI

/// The RetroStore tab: the store's Model I titles, each with its picture and a button.
///
/// A phone has no hover, so a title this machine cannot run says why under its greyed button,
/// with the switch that would let it load beside it. The reason is also the button's help, so
/// an iPad's pointer finds it on hover, as the desktop's does.
struct StoreTab: View {
    /// How many titles there are, with the noun agreeing: it said "1 titles".
    static func titlesLine(_ n: Int) -> String {
        "\(n) \(n == 1 ? "title" : "titles") for the Model I, from retrostore.org"
    }

    let store: StoreModel
    var onLoad: (String) -> Void
    var onSwitch: (String) -> Void
    /// Part of a title's name or author: hundreds of titles, and nothing to find one by.
    @State private var filter = ""

    var body: some View {
        List {
            switch store.rows.status {
            case "failed":
                Section {
                    Text(store.rows.why).foregroundStyle(.red)
                    Button("Try again") { store.open(again: true) }
                }

            case "ready":
                Section {
                    TextField("Filter by name or author", text: $filter)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    if store.rows.titles.isEmpty {
                        Text("The store lists no Model I titles just now.").foregroundStyle(.secondary)
                    } else if !store.rows.titles.contains(where: { $0.matches(filter) }) {
                        Text("No title or author contains \"\(filter.trimmingCharacters(in: .whitespaces))\".")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(store.rows.titles.filter { $0.matches(filter) }) { title in
                        StoreRow(
                            title: title,
                            picture: store.pictures[title.id],
                            onLoad: { onLoad(title.id) },
                            onSwitch: { onSwitch(title.id) }
                        )
                    }
                } header: {
                    HStack {
                        Text(Self.titlesLine(store.rows.titles.count))
                        Spacer()
                        if store.rows.retry {
                            Button("Try again") { store.open(again: true) }
                        }
                    }
                }

            default:
                HStack(spacing: 12) {
                    ProgressView()
                    Text("Asking retrostore.org for its Model I titles…")
                }
            }
        }
        // Every time the tab shows: the first time opens the store, and after that it reads
        // the rows again against whatever the machine has become since.
        .task { store.open() }
    }
}

private enum StoreTabLayout {
    /// The side of the square a picture is fitted into.
    static let picture: CGFloat = 72
}

private struct StoreRow: View {
    let title: StoreRows.Title
    let picture: UIImage?
    var onLoad: () -> Void
    var onSwitch: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 4).fill(Color(.secondarySystemFill))
                if let picture {
                    // Fitted, not cropped: some of the store's pictures are portrait.
                    Image(uiImage: picture).resizable().scaledToFit()
                }
            }
            .frame(width: StoreTabLayout.picture, height: StoreTabLayout.picture)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            // A picture of the title named beside it, which VoiceOver read as an unnamed image.
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 4) {
                Text(title.name).font(.headline).lineLimit(1)
                if !about.isEmpty {
                    Text(about).font(.caption).foregroundStyle(.secondary)
                }
                if !title.description.isEmpty {
                    Text(title.description)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
                // Styled buttons, each its own target: a list row with plain buttons in it
                // presses every one of them at once.
                HStack(spacing: 8) {
                    switch title.state {
                    case "ready":
                        Button(title.button ?? "Load", action: onLoad)
                            .buttonStyle(.borderedProminent)
                    case "waiting":
                        Button("Fetching…") {}.buttonStyle(.bordered).disabled(true)
                    default:
                        Button("Load") {}
                            .buttonStyle(.bordered)
                            .disabled(true)
                            .help(title.why ?? "")
                    }
                    if title.state == "blocked", let label = title.switchLabel {
                        Button(label, action: onSwitch).buttonStyle(.borderedProminent)
                    }
                }
                if let why = title.why {
                    Text(why).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .padding(.vertical, 4)
    }

    /// "author, year, size", with whatever the store left out left out.
    private var about: String {
        [
            title.author.isEmpty ? nil : title.author,
            title.year.map { String($0) },
            title.size.map(human),
        ]
        .compactMap { $0 }
        .joined(separator: ", ")
    }
}
