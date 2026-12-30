import BeebeebWide
import SwiftUI

/// "Continue without a backup" (PI-B05): the normal Welcome for the rest of this run. The files stay where they are.
@MainActor
final class WelcomeBackups: ObservableObject {
    static let shared = WelcomeBackups()
    @Published var declined = false
}

/// Welcome when iCloud holds a backup: one (PI-B05) or several (PI-B05b), the newest ticked.
struct BackupFoundView: View {
    let files: [BackupFile]
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @State private var picked: URL?

    private var sorted: [BackupFile] { files.sorted { $0.ms > $1.ms } }
    /// The newest until the person picks one, and again when the picked one is gone.
    private var chosen: BackupFile? { sorted.first { $0.url == picked } ?? sorted.first }

    private var many: Bool { sorted.count > 1 }

    var body: some View {
        ByWindow { blockPage } phone: { phonePage }
    }

    private var brand: some View {
        Wordmark()
    }

    private var titleText: some View {
        Text(many ? String(localized: "We found \(sorted.count) backups") : String(localized: "We found a backup"))
            .font(.largeTitle.weight(.bold)).tracking(-1).fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("found-title")
    }

    private var leadText: some View {
        Text(many ? String(localized: "They are in your iCloud. Choose the one to open.")
                  : String(localized: "It's in your iCloud. Open it to get your vault back on this \(BBDevice.word)."))
            .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
    }

    private var listCard: some View {
        VStack(spacing: 0) {
            ForEach(Array(sorted.enumerated()), id: \.element.id) { i, file in
                if i > 0 { Divider().padding(.leading, 56) }
                if many {
                    Button { picked = file.url } label: { row(file, ticked: file.url == chosen?.url) }
                        .buttonStyle(.plain).accessibilityIdentifier("found-row-\(i)")
                        .accessibilityAddTraits(file.url == chosen?.url ? .isSelected : [])
                } else {
                    row(file, ticked: false).accessibilityElement(children: .combine).accessibilityIdentifier("found-row-0")
                }
            }
        }
        .card(t)
    }

    private var footer: some View {
        Text(many ? String(localized: "Each opens only with the 12 words of its vault.")
                  : String(localized: "Only your 12 words open it. Without them nobody can."))
            .font(.footnote).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("found-footer")
    }

    private var errorLine: some View {
        ErrorLine(text: app.error)
    }

    private var actions: some View {
        VStack(spacing: 6) {
            PrimaryButton(title: "Open this backup", busy: false, id: "found-open") {
                if let chosen { OpenBackup.shared.open(.cloud(chosen)) }
            }
            TextAction(title: "Continue without a backup", id: "found-continue", color: t.textSecondary) {
                WelcomeBackups.shared.declined = true
            }
        }
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            brand.blockPart(.head)
            titleText.blockPart(.head)
            leadText.blockPart(.head)
            listCard.blockPart(.aside)
            footer
            errorLine
            actions
        }
    }

    private var phonePage: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                brand.padding(.top, Space.xl)
                Spacer().frame(height: 72)
                titleText
                leadText.padding(.top, Space.md)
                listCard.padding(.top, Space.lg)
                footer.padding(.top, Space.md)
                errorLine.padding(.top, Space.md)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 20).padding(.bottom, 12)
        }
        .safeAreaInset(edge: .bottom) {
            actions.padding(.horizontal, 20).padding(.top, 10).padding(.bottom, 12).background(t.bg)
        }
    }

    /// Model, date and items; before the file is read here, date and size. A damaged file is listed like any other:
    /// opening it says what is wrong (PI-B06d).
    private func row(_ file: BackupFile, ticked: Bool) -> some View {
        let when = BackupText.when(BackupText.date(ms: file.ms))
        let amount: String
        if let n = file.info?.items {
            amount = n == 1 ? String(localized: "1 item") : String(localized: "\(Int(n)) items")
        } else {
            amount = BackupText.size(file.bytes)
        }
        let model = file.info?.device
        return HStack(spacing: 12) {
            Image(systemName: "iphone").font(.callout).foregroundStyle(t.textSecondary)
                .frame(width: 30, height: 30).background(t.tile, in: RoundedRectangle(cornerRadius: 8))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: model ?? when).font(.body).foregroundStyle(t.text)
                Text(verbatim: model == nil ? amount : "\(when) · \(amount)").font(.callout).foregroundStyle(t.textTertiary)
            }
            Spacer(minLength: 0)
            if ticked { Image(systemName: "checkmark").font(.body).foregroundStyle(t.text).accessibilityHidden(true) }
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}
