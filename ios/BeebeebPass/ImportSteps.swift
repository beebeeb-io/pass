import BeebeebWide
import SwiftUI

/// Core's one list of where an export file comes from (`importSources()`): the steps to make the file and whether it
/// is made on a computer. One list for every app; the iPhone only shows it.
enum ImportSteps {
    struct Row {
        let name: String
        let steps: [String]
        let computer: Bool
    }

    /// By core's source id (the slug of `ImportSource`). Read once: the list is fixed.
    private static let rows: [String: Row] = {
        var out: [String: Row] = [:]
        for s in importSources() { out[s.id] = Row(name: s.name, steps: s.steps, computer: s.computer) }
        return out
    }()

    static func name(for id: String) -> String? { rows[id]?.name }
    static func steps(for id: String) -> [String] { rows[id]?.steps ?? [] }
    static func computer(for id: String) -> Bool { rows[id]?.computer ?? false }
}

/// The sheet of the steps to get the export file out of a manager, opened by a press on its row (setup and Settings).
/// The steps are the rows of "Turn on AutoFill"; "Choose the file" goes on to the picker. The file stays on this device.
struct ImportStepsSheet: View {
    @Environment(\.theme) private var t
    let source: ImportSource
    /// The vault belongs to an account: "or import it in your browser at pass.beebeeb.io" can be offered.
    let hasAccount: Bool
    let close: () -> Void
    let choose: () -> Void
    @State private var height: CGFloat = 480
    @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 28

    private var title: String { String(localized: "Get your passwords out of \(source.exportName)") }

    /// With `computer`: made on a computer. The browser half only with an account.
    private var computerNote: String? {
        guard source.computer else { return nil }
        return hasAccount
            ? String(localized: "The file is made on a computer. Send it to this \(BBDevice.word) with AirDrop or Files, or import it in your browser at pass.beebeeb.io.")
            : String(localized: "The file is made on a computer. Send it to this \(BBDevice.word) with AirDrop or Files.")
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                HStack {
                    Button(action: close) {
                        Image(systemName: "xmark").font(.system(size: 17, weight: .medium)).foregroundStyle(t.text)
                            .frame(width: 44, height: 44).contentShape(Circle())
                            .glassEffect(.regular.interactive(), in: Circle())
                    }
                    .buttonStyle(.plain).accessibilityLabel(Text("Close")).accessibilityIdentifier("import-steps-close")
                    Spacer()
                }
                Text(title).font(.title.weight(.bold)).foregroundStyle(t.text).padding(.horizontal, 4)
                    .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("import-steps-title")
                VStack(spacing: 0) {
                    ForEach(Array(source.steps.enumerated()), id: \.offset) { i, step in
                        if i > 0 { Divider().padding(.leading, 56).padding(.trailing, 16) }
                        stepRow(i + 1, step)
                    }
                }.background(t.card, in: RoundedRectangle(cornerRadius: 26, style: .continuous)).accessibilityIdentifier("import-steps-list")
                if let computerNote {
                    Text(computerNote).font(.subheadline).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
                        .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("import-steps-computer")
                }
                PrimaryButton(title: String(localized: "Choose the file"), busy: false, id: "import-steps-choose", action: choose)
            }
            .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 12)
            .onGeometryChange(for: CGFloat.self) { $0.size.height + 16 } action: { height = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        .bbSheet(t)
    }

    /// A numbered row as "Turn on AutoFill" draws its steps.
    private func stepRow(_ n: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(n, format: .number).font(.subheadline.weight(.semibold)).foregroundStyle(t.text)
                .frame(minWidth: badge, minHeight: badge)
                .background(Color.solid(light: 0xEDEDF0, dark: 0x3A3A3C), in: RoundedRectangle(cornerRadius: Radius.lg))
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
                .accessibilityHidden(true)
            Text(text).font(.body).foregroundStyle(t.text).frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("import-step-\(n)")
    }
}
