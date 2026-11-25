import SwiftUI
import UniformTypeIdentifiers

// po-i2: first run offline. Welcome (PI-O01), create (PI-K10..K14, PI-O60..O62c), local lock (PI-O04, O50..O52, O05..O05c).
// Copy comes from board/briefs/master-key-copy.md: the 12 words are "Master key".

// MARK: shared bits

/// "Offline" pill (PI-O04). po-i4 reuses it for the vault header.
struct OfflinePill: View {
    @Environment(\.theme) private var t
    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: "icloud.slash").font(.system(size: 12, weight: .medium))
            Text("Offline").font(.system(size: 13, weight: .semibold))
        }
        .foregroundStyle(t.textSecondary)
        .padding(.horizontal, 10).padding(.vertical, 4)
        .background(t.badge, in: Capsule())
        .accessibilityIdentifier("offline-pill")
    }
}

private struct DimWhenDisabled: ViewModifier {
    @Environment(\.isEnabled) private var enabled
    func body(content: Content) -> some View { content.opacity(enabled ? 1 : 0.45) }
}

/// Same box as `PrimaryButton`, outlined: Welcome's "Sign in" and the secondary choices.
private struct OutlineButton: View {
    @Environment(\.theme) private var t
    let title: String
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text(title).font(.system(size: 17, weight: .semibold))
                .frame(maxWidth: .infinity).frame(height: 50)
                .foregroundStyle(t.text)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }.accessibilityIdentifier(id)
    }
}

private struct TextAction: View {
    @Environment(\.theme) private var t
    let title: String
    var id: String
    var icon: String? = nil
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                if let icon { Image(systemName: icon).font(.system(size: 16)) }
                Text(title).font(.system(size: 17, weight: .semibold))
            }.foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).frame(height: 44)
        }.accessibilityIdentifier(id)
    }
}

/// Primary button with an optional leading symbol (Face ID glyph, key).
private struct IconPrimaryButton: View {
    @Environment(\.theme) private var t
    let title: String
    var icon: String
    var busy = false
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy { ProgressView().tint(t.accentTextOn) } else {
                    HStack(spacing: 8) {
                        Image(systemName: icon).font(.system(size: 17, weight: .regular))
                        Text(title).font(.system(size: 17, weight: .semibold))
                    }
                }
            }
            .frame(maxWidth: .infinity).frame(height: 50)
            .foregroundStyle(t.accentTextOn)
            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
        }.modifier(DimWhenDisabled()).disabled(busy).accessibilityIdentifier(id)
    }
}

/// Back chevron with the previous step's name; with `lit` it carries the four-segment step bar (PI-K10..K14, O60).
private struct LocalHeader: View {
    @Environment(\.theme) private var t
    var back: String? = nil
    var backId = "local-back"
    var lit: Int? = nil
    var name = ""
    var action: () -> Void = {}
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            if let back {
                Button(action: action) { Label(back, systemImage: "chevron.left").font(.system(size: 17)) }
                    .foregroundStyle(t.text).accessibilityIdentifier(backId)
            } else { Color.clear.frame(height: 22) }
            if let lit {
                HStack(spacing: 8) {
                    HStack(spacing: 8) {
                        ForEach(1...4, id: \.self) { i in
                            Capsule().fill(i <= lit ? t.text : t.cardBorder).frame(height: 2)
                                .accessibilityIdentifier(i <= lit ? "step-seg-on" : "step-seg-off")
                        }
                    }
                    Text("\(lit) of 4").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize()
                    Text(name).font(.system(size: 13, design: .monospaced)).foregroundStyle(t.textSecondary).fixedSize()
                }.accessibilityIdentifier("step-bar")
            }
        }
    }
}

private struct ScreenTitle: View {
    @Environment(\.theme) private var t
    let title: String
    var sub: String? = nil
    var center = false
    var body: some View {
        VStack(alignment: center ? .center : .leading, spacing: Space.md) {
            Text(title).font(.system(size: 34, weight: .bold)).tracking(-0.8)
                .multilineTextAlignment(center ? .center : .leading)
            if let sub {
                Text(sub).font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    .multilineTextAlignment(center ? .center : .leading)
            }
        }.frame(maxWidth: .infinity, alignment: center ? .center : .leading)
    }
}

/// Alert box: danger tone (red) or neutral (grey), a bold title and a body.
private struct ToneAlert: View {
    @Environment(\.theme) private var t
    let danger: Bool
    let title: String
    let text: String
    var id: String
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: danger ? "exclamationmark.circle" : "info.circle").font(.system(size: 18))
                .foregroundStyle(danger ? t.red : t.textSecondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 16, weight: .semibold))
                Text(text).font(.system(size: 16)).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(danger ? t.red.opacity(0.14) : t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// Password field with lock icon, eye toggle and an optional outer focus binding.
private struct PwField: View {
    @Environment(\.theme) private var t
    let label: String
    var placeholder = ""
    @Binding var text: String
    var id: String
    var focus: FocusState<Bool>.Binding? = nil
    @Binding var reveal: Bool
    var onSubmit: () -> Void = {}
    @FocusState private var ownFocus: Bool
    var body: some View {
        let f = focus ?? $ownFocus
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 10) {
                Image(systemName: "lock").foregroundStyle(t.textTertiary).frame(width: 18)
                Group {
                    if reveal { TextField(placeholder, text: $text) } else { SecureField(placeholder, text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .focused(f).accessibilityIdentifier(id).submitLabel(.next).onSubmit(onSubmit)
                Button { reveal.toggle() } label: {
                    Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                }.accessibilityIdentifier("\(id)-reveal")
            }
            .font(.system(size: 17))
            .padding(.horizontal, 14).frame(height: 46)
            .background(f.wrappedValue ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(f.wrappedValue ? t.accentDeep : t.cardBorder, lineWidth: f.wrappedValue ? 1.5 : 0.5))
        }
    }
}

/// Strength bar (4 segments) and its label, from `local_password_check`.
private struct StrengthBar: View {
    @Environment(\.theme) private var t
    let password: String
    let minLength: Int
    let score: Int
    var body: some View {
        let short = password.count < minLength
        let lit = password.isEmpty ? 0 : (short ? 1 : max(2, min(4, score)))
        let color: Color = short ? t.red : (lit >= 4 ? t.green : (lit == 3 ? t.green : t.accentDeep))
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                ForEach(1...4, id: \.self) { i in Capsule().fill(i <= lit ? color : t.cardBorder).frame(height: 3) }
            }
            Text(password.isEmpty ? "" : short ? "Needs at least \(minLength) characters, \(minLength - password.count) more."
                 : ["", "Weak.", "Okay.", "Good.", "Strong."][min(4, max(1, score))])
                .font(.system(size: 14)).foregroundStyle(t.textSecondary).fixedSize()
        }.accessibilityIdentifier("strength")
    }
}

private struct WordCell: View {
    @Environment(\.theme) private var t
    let n: Int
    let word: String
    var body: some View {
        HStack(spacing: 8) {
            Text("\(n)").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 18, alignment: .trailing)
            Text(word).font(.system(size: 16, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10).frame(height: 38)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityElement(children: .ignore).accessibilityLabel(word).accessibilityIdentifier("word-cell-\(n)")
    }
}

private struct ShareFileSheet: UIViewControllerRepresentable {
    let url: URL
    let done: () -> Void
    func makeUIViewController(context: Context) -> UIActivityViewController {
        let c = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        c.completionWithItemsHandler = { _, _, _, _ in done() }
        return c
    }
    func updateUIViewController(_ c: UIActivityViewController, context: Context) {}
}

private struct SharedFile: Identifiable { let id = UUID(); let url: URL }

/// Files that hold secrets and are handed to the share sheet; swept from the temp folder at every launch.
enum SecretFile {
    static let leftoverNames = ["beebeeb-master-key.txt", "import-report.csv", "beebeeb-pass.bbpass-backup"]

    /// Writes `text` into `dir` (default: the temp folder) with complete file protection; returns its URL.
    static func write(_ name: String, _ text: String, in dir: URL = FileManager.default.temporaryDirectory) -> URL? {
        let u = dir.appendingPathComponent(name)
        do { try Data(text.utf8).write(to: u, options: [.atomic, .completeFileProtection]); return u } catch { return nil }
    }

    /// Deletes the known leftovers from `dir`. Called once at launch, before the first screen.
    static func sweepLeftovers(in dir: URL = FileManager.default.temporaryDirectory) {
        for n in leftoverNames { try? FileManager.default.removeItem(at: dir.appendingPathComponent(n)) }
    }
}

private func tempFile(_ name: String, _ text: String) -> URL? { SecretFile.write(name, text) }

// MARK: Welcome (PI-O01)

struct WelcomeView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t

    private func row(_ icon: String, _ title: String, _ sub: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.system(size: 20, weight: .light)).foregroundStyle(t.textSecondary).frame(width: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 17))
                Text(sub).font(.system(size: 16)).foregroundStyle(t.textTertiary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 12)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Wordmark().padding(.top, Space.xl)
            Spacer().frame(height: 72)
            Text("Welcome to Beebeeb Pass").font(.system(size: 40, weight: .bold)).tracking(-1)
                .fixedSize(horizontal: false, vertical: true)
            Text("Passwords, notes and keys, in one vault.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                .padding(.top, Space.md)
            VStack(spacing: 0) {
                row("lock", "Encrypted on this iPhone", "Beebeeb can't read it.")
                Divider().padding(.leading, 58)
                row("icloud.slash", "No account needed", "Your vault stays on this iPhone.")
                Divider().padding(.leading, 58)
                row("person.2", "Sync is optional", "Sign in to a Beebeeb account to sync.")
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .padding(.top, Space.lg)
            Spacer()
            VStack(spacing: 12) {
                PrimaryButton(title: "Use offline", busy: false, id: "use-offline") { app.startLocalSetup() }
                OutlineButton(title: "Sign in", id: "welcome-sign-in") { app.showSignIn = true }
                Text("Sync needs a Beebeeb account.").font(.system(size: 14)).foregroundStyle(t.textTertiary)
                    .frame(maxWidth: .infinity).padding(.top, 4)
                ErrorLine(text: app.error)
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }
}

// MARK: create flow

/// Routes `Stage.localSetup(step)` to its screen.
struct LocalSetupView: View {
    @EnvironmentObject var app: AppModel
    let step: LocalStep
    var body: some View {
        switch step {
        case .master: LocalMasterKeyView()
        case .confirm: LocalConfirmView()
        case .password: LocalPasswordView()
        case .faceId: FaceIdOfferView(local: true)
        case .importFiles: LocalImportView()
        }
    }
}

/// PI-K10: the 12 words, once. No Later, no skip.
struct LocalMasterKeyView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var saved = false
    @State private var copied = false
    @State private var shared: SharedFile?

    private var text: String { app.localWords.joined(separator: " ") }

    private func copy() {
        // Gone from the clipboard after 60 s, and never handed to other devices.
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: text]],
                                      options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = true
    }

    private func save() {
        let body = "Beebeeb master key\n\n" + app.localWords.enumerated().map { "\($0.offset + 1). \($0.element)" }.joined(separator: "\n")
            + "\n\nAnyone with these words can open your vault. Keep this file somewhere safe, outside Beebeeb.\n"
        if let u = tempFile("beebeeb-master-key.txt", body) { shared = SharedFile(url: u) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            LocalHeader(back: "Welcome", backId: "master-back", lit: 1, name: "Master key") { app.cancelLocalSetup() }
            ScreenTitle(title: "Your master key",
                        sub: "Your master key: 12 words. Your password only unlocks it on this device. Anyone with these words can open your vault; without them, a forgotten password means the data is gone. Beebeeb can't recover it.")
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                ForEach(Array(app.localWords.enumerated()), id: \.offset) { WordCell(n: $0.offset + 1, word: $0.element) }
            }
            HStack(spacing: 10) {
                smallButton(copied ? "Copied" : "Copy", icon: copied ? "checkmark" : "doc.on.doc", id: "master-copy", action: copy)
                smallButton("Save as file", icon: "square.and.arrow.down", id: "master-save", action: save)
            }
            Text("Write them on paper. Don't screenshot them or send them.").font(.system(size: 15)).foregroundStyle(t.textTertiary)
            Toggle(isOn: $saved) { Text("I have saved my master key somewhere safe, outside Beebeeb.").font(.system(size: 15)).multilineTextAlignment(.leading) }
                .toggleStyle(CheckToggle()).accessibilityIdentifier("master-saved")
            ErrorLine(text: app.error)
            Spacer(minLength: 0)
            PrimaryButton(title: "I saved it, verify", busy: false, id: "master-verify") { app.localSetupBack(to: .confirm) }
                .modifier(DimWhenDisabled()).disabled(!saved)
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
        .sheet(item: $shared) { f in ShareFileSheet(url: f.url) { try? FileManager.default.removeItem(at: f.url); shared = nil } }
    }

    private func smallButton(_ title: String, icon: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) { Image(systemName: icon); Text(title).font(.system(size: 17, weight: .semibold)) }
                .padding(.horizontal, 16).frame(height: 44)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }.foregroundStyle(t.text).accessibilityIdentifier(id)
    }
}

/// PI-K11 / PI-K11b: three words the crate asks for.
struct LocalConfirmView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var answers = ["", "", ""]
    @FocusState private var focus: Int?

    private var positions: [Int] { Array(app.localChallenge.prefix(3)) }
    private var complete: Bool { answers.prefix(positions.count).allSatisfy { !$0.trimmingCharacters(in: .whitespaces).isEmpty } && !positions.isEmpty }

    private func go() { guard complete else { return }; app.localConfirm(Array(answers.prefix(positions.count))) }

    var body: some View {
        let list = positions.count == 3 ? "\(positions[0]), \(positions[1]) and \(positions[2])" : positions.map(String.init).joined(separator: ", ")
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                LocalHeader(back: "Master key", backId: "confirm-back", lit: 1, name: "Master key") { app.localSetupBack(to: .master) }
                ScreenTitle(title: "Confirm your master key", sub: "Type words \(list) of your master key.")
                ForEach(Array(positions.enumerated()), id: \.offset) { i, p in
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Word \(p)").font(.system(size: 15, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                            .accessibilityIdentifier("confirm-label-\(i + 1)")
                        TextField("", text: $answers[i])
                            .font(.system(size: 18, design: .monospaced))
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .focused($focus, equals: i).submitLabel(i == positions.count - 1 ? .go : .next)
                            .onSubmit { if i < positions.count - 1 { focus = i + 1 } else { go() } }
                            .accessibilityIdentifier("confirm-word-\(i + 1)")
                            .padding(.horizontal, 14).frame(height: 46)
                            .background(focus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .overlay(RoundedRectangle(cornerRadius: Radius.xl)
                                .stroke(app.wrongWords ? t.red : (focus == i ? t.accentDeep : t.cardBorder), lineWidth: app.wrongWords || focus == i ? 1.5 : 0.5))
                    }
                }
                if app.wrongWords {
                    Text("These words don't match your master key. Check them against what you saved.")
                        .font(.system(size: 15)).foregroundStyle(t.redText).accessibilityIdentifier("wrong-words")
                }
                ErrorLine(text: app.error)
                HStack {
                    Spacer()
                    Button("Show the words again") { app.localSetupBack(to: .master) }
                        .underline().font(.system(size: 16)).foregroundStyle(t.text).accessibilityIdentifier("show-words-again")
                }
                PrimaryButton(title: "Confirm", busy: false, id: "confirm-words", action: go).modifier(DimWhenDisabled()).disabled(!complete)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .onChange(of: answers) { _, _ in if app.wrongWords { app.wrongWords = false } }
        .onAppear { answers = ["", "", ""]; focus = 0 }
    }
}

/// PI-K12 / PI-K12b: the password for this device. Continue writes the vault.
struct LocalPasswordView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var pw = ""
    @State private var again = ""
    @State private var reveal = false
    @FocusState private var focused: Bool

    private var check: PasswordCheckFfi { localPasswordCheck(password: pw) }
    private var valid: Bool { check.ok && pw == again }

    private func go() { guard valid, !app.busy else { return }; let p = pw; Task { await app.localFinish(password: p) } }

    var body: some View {
        let c = check
        let minLen = Int(c.minLength)
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                LocalHeader(back: "Master key", backId: "password-back", lit: 2, name: "Password") { app.localSetupBack(to: .master) }
                ScreenTitle(title: "Choose a password for this device", sub: "Your password only unlocks your master key on this device.")
                PwField(label: "Password", text: $pw, id: "local-password", focus: $focused, reveal: $reveal)
                StrengthBar(password: pw, minLength: minLen, score: Int(c.score))
                PwField(label: "Confirm password", placeholder: "Type it again", text: $again, id: "local-password-again", reveal: $reveal, onSubmit: go)
                if !again.isEmpty && pw != again {
                    Text("The two passwords don't match.").font(.system(size: 14)).foregroundStyle(t.redText)
                }
                Text(pw.count < minLen ? "Mix upper and lowercase, and add a number or symbol."
                     : "Beebeeb can't reset it: there's no account behind this vault. If you forget it, only your master key opens it.")
                    .font(.system(size: 15)).foregroundStyle(t.textTertiary).accessibilityIdentifier("password-hint")
                ErrorLine(text: app.error)
                PrimaryButton(title: "Continue", busy: app.busy, id: "password-continue", action: go).modifier(DimWhenDisabled()).disabled(!valid)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .onAppear { focused = true }
    }
}

// MARK: import (PI-K14, PI-O60..O62c)

enum ImportSource: CaseIterable, Identifiable {
    case onePassword, bitwarden, chrome, onePasswordCsv
    var id: Self { self }
    var name: String {
        switch self {
        case .onePassword, .onePasswordCsv: return "1Password"
        case .bitwarden: return "Bitwarden"
        case .chrome: return "Chrome"
        }
    }
    var rowTitle: String { self == .onePasswordCsv ? "1Password CSV" : name }
    var sub: String {
        switch self {
        case .onePassword: return ".1pux export"
        case .bitwarden: return ".json export"
        case .chrome: return "Passwords .csv"
        case .onePasswordCsv: return ".csv export"
        }
    }
    var letter: String { self == .chrome ? "C" : self == .bitwarden ? "B" : "1" }
    var format: String {
        switch self {
        case .onePassword: return "1pux"
        case .bitwarden: return "bitwarden-json"
        case .chrome: return "chrome-csv"
        case .onePasswordCsv: return "1password-csv"
        }
    }
    var title: String { "Import from \(name)" }
}

struct ImportPending {
    let source: ImportSource
    let fileName: String
    let size: Int
    let data: Data
    let preview: ImportPreview
    var found: Int { Int(preview.total) + preview.skipped.count }
}

struct ImportDone {
    let source: ImportSource
    let fileName: String
    let imported: Int
    let found: Int
    let skipped: [SkippedItem]
    var partial: Bool
}

enum ImportScreen {
    case offer
    case preview(ImportPending)
    case running(ImportPending)
    case done(ImportDone)
    case failed(ImportSource, String)
}

@MainActor
final class ImportModel: ObservableObject {
    @Published var screen: ImportScreen = .offer
    /// Presents the picker. SwiftUI clears it when the picker dismisses, before the completion runs,
    /// so the source the completion needs is kept apart in `pickedSource`.
    @Published var picking: ImportSource? { didSet { if let p = picking { pickedSource = p } } }
    private(set) var pickedSource: ImportSource?
    private var lastSource: ImportSource = .onePassword

    static func sizeText(_ n: Int) -> String {
        n >= 1_000_000 ? String(format: "%.1f MB", Double(n) / 1_000_000) : n >= 1000 ? "\(n / 1000) KB" : "\(n) B"
    }

    /// A picked or debug-supplied file: the preview runs off the main thread, nothing is stored.
    func load(_ url: URL, source: ImportSource) async {
        lastSource = source
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let name = url.lastPathComponent
        let data: Data
        do { data = try Data(contentsOf: url) } catch { screen = .failed(source, "That file couldn't be read. Choose another file, or pick another source."); return }
        let fmt = source.format
        let r: Result<ImportPreview, Error> = await Task.detached {
            do { return .success(try importPreview(format: fmt, data: data)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure:
            screen = .failed(source, "That file isn't a \(source.name) export. Choose the file \(source.name) saved when you exported, or pick another source.")
        case .success(let p):
            if p.total == 0 {
                screen = .failed(source, "That file has no items to import. Choose the file \(source.name) saved when you exported, or pick another source.")
            } else { screen = .preview(ImportPending(source: source, fileName: name, size: data.count, data: data, preview: p)) }
        }
    }

    /// The picker's completion: loads with the source captured when the picker opened.
    func finishPick(_ result: Result<URL, Error>) {
        guard let s = pickedSource else { return }
        pickedSource = nil
        if case .success(let u) = result { Task { await load(u, source: s) } }
    }

    func chooseAnother() { picking = lastSource }

    /// Writes into "Personal" off the main thread. A thrown commit shows the failed screen with the error as body.
    func commit(_ p: ImportPending, session: PassSession, vaultId: String) async {
        screen = .running(p)
        let fmt = p.source.format, data = p.data
        let r: Result<ImportOutcome, Error> = await Task.detached(priority: .userInitiated) {
            do { return .success(try session.importCommit(vaultId: vaultId, format: fmt, data: data)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure(let e): screen = .failed(p.source, AppModel.message(e))
        case .success(let o):
            let skipped = p.preview.skipped + o.failed
            screen = .done(ImportDone(source: p.source, fileName: p.fileName, imported: Int(o.imported), found: p.found,
                                      skipped: skipped, partial: !o.failed.isEmpty))
        }
    }

    #if DEBUG
    /// Frame demo data for the states the simulator cannot reach by hand (PI-O60..O62c).
    func debug(_ name: String) {
        let skips = [SkippedItem(label: "a", reason: "type not supported"), SkippedItem(label: "b", reason: "type not supported"),
                     SkippedItem(label: "c", reason: "type not supported"), SkippedItem(label: "d", reason: "no password"),
                     SkippedItem(label: "e", reason: "no password"), SkippedItem(label: "f", reason: "already in your vault")]
        let prev = ImportPreview(total: 206, logins: 171, notes: 14, cards: 12, identities: 0, other: 9, skipped: skips)
        let p = ImportPending(source: .onePassword, fileName: "1password-export.1pux", size: 2_100_000, data: Data(), preview: prev)
        switch name {
        case "import-preview": screen = .preview(p)
        case "import-progress": screen = .running(p)
        case "import-done": screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 206, found: 212, skipped: skips, partial: false))
        case "import-partial":
            let eight = skips + [SkippedItem(label: "g", reason: "save failed"), SkippedItem(label: "h", reason: "save failed")]
            screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 204, found: 212, skipped: eight, partial: true))
        case "import-failed":
            screen = .failed(.onePassword, "That file isn't a 1Password export. Choose the file 1Password saved when you exported, or pick another source.")
        case "import-pickrace": Task { await pickRace() }
        default: break
        }
    }

    /// Simulates the picker dismissing (which clears `picking`) before its completion runs, then a real pick.
    /// Passes when the pick reaches `load` (the screen leaves the offer); logs PICKRACE PASS/FAIL.
    func pickRace() async {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("not-an-export.txt")
        try? Data("hello".utf8).write(to: url)
        picking = .bitwarden
        picking = nil   // what the fileImporter binding setter does on dismiss
        finishPick(.success(url))
        for _ in 0..<50 { if case .offer = screen { try? await Task.sleep(nanoseconds: 100_000_000) } else { break } }
        if case .offer = screen { NSLog("PICKRACE FAIL: pick dropped") } else { NSLog("PICKRACE PASS") }
    }
    #endif
}

struct LocalImportView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = ImportModel()
    @State private var shared: SharedFile?

    private var debugFile: String? {
        #if DEBUG
        UserDefaults.standard.string(forKey: "BBDebugImportFile")
        #else
        nil
        #endif
    }

    private func pick(_ s: ImportSource) {
        if let path = debugFile { Task { await model.load(URL(fileURLWithPath: path), source: s) } }
        else { model.picking = s }
    }

    var body: some View {
        Group {
            switch model.screen {
            case .offer: offer
            case .preview(let p): preview(p)
            case .running(let p): running(p)
            case .done(let d): done(d)
            case .failed(let s, let msg): failed(s, msg)
            }
        }
        .fileImporter(isPresented: Binding(get: { model.picking != nil }, set: { if !$0 { model.picking = nil } }),
                      allowedContentTypes: [.item]) { result in
            model.finishPick(result)
        }
        .sheet(item: $shared) { f in ShareFileSheet(url: f.url) { try? FileManager.default.removeItem(at: f.url); shared = nil } }
        .onAppear {
            #if DEBUG
            if let n = app.debugStageName, n.hasPrefix("import-") { model.debug(n) }
            #endif
        }
    }

    // PI-K14
    private var offer: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            LocalHeader(lit: 4, name: "Import")
            ScreenTitle(title: "Bring your passwords", sub: "Import from another password manager now, or start with an empty vault.")
            VStack(spacing: 0) {
                ForEach(Array(ImportSource.allCases.enumerated()), id: \.element) { i, s in
                    if i > 0 { Divider().padding(.leading, 70) }
                    Button { pick(s) } label: {
                        HStack(spacing: 14) {
                            Text(s.letter).font(.system(size: 15, weight: .bold)).frame(width: 36, height: 36)
                                .background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            VStack(alignment: .leading, spacing: 1) {
                                Text(s.rowTitle).font(.system(size: 17)); Text(s.sub).font(.system(size: 16)).foregroundStyle(t.textTertiary)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.system(size: 13)).foregroundStyle(t.textQuaternary)
                        }.padding(.horizontal, 16).padding(.vertical, 12).contentShape(Rectangle())
                    }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("import-source-\(s.format)")
                }
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            Text("The file is read and encrypted on this iPhone. Nothing is sent anywhere.").font(.system(size: 15)).foregroundStyle(t.textTertiary)
            ErrorLine(text: app.error)
            Spacer(minLength: 0)
            PrimaryButton(title: "Open my vault", busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
            Text("You can import later from Settings > Data.").font(.system(size: 15)).foregroundStyle(t.textTertiary).frame(maxWidth: .infinity)
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func countsLine(_ p: ImportPreview) -> String {
        func n(_ v: UInt64, _ one: String, _ many: String) -> String? { v == 0 ? nil : "\(v) \(v == 1 ? one : many)" }
        return [n(p.logins, "login", "logins"), n(p.notes, "note", "notes"), n(p.cards, "card", "cards"),
                n(p.identities, "identity", "identities"), n(p.other, "other", "other")].compactMap { $0 }.joined(separator: ", ")
    }

    // PI-O60
    private func preview(_ p: ImportPending) -> some View {
        let groups = Dictionary(grouping: p.preview.skipped, by: { $0.reason }).sorted { $0.value.count > $1.value.count || ($0.value.count == $1.value.count && $0.key < $1.key) }
        return VStack(alignment: .leading, spacing: Space.lg) {
            LocalHeader(back: "Back", backId: "preview-back", lit: 4, name: "Import") { model.screen = .offer }
            ScreenTitle(title: p.source.title, sub: "Read and encrypted on this iPhone. Nothing is sent anywhere.")
            VStack(alignment: .leading, spacing: 8) {
                sectionLabel("FILE")
                HStack(spacing: 14) {
                    Image(systemName: "doc").font(.system(size: 20, weight: .light)).foregroundStyle(t.textSecondary).frame(width: 28)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.fileName).font(.system(size: 17)).lineLimit(1)
                        Text("From Files · \(ImportModel.sizeText(p.size))").font(.system(size: 16)).foregroundStyle(t.textTertiary)
                    }.accessibilityIdentifier("preview-file")
                    Spacer()
                }.padding(.horizontal, 16).padding(.vertical, 12).card(t)
            }
            VStack(alignment: .leading, spacing: 8) {
                sectionLabel("\(p.found) FOUND, \(p.preview.skipped.count) SKIPPED").accessibilityIdentifier("preview-found")
                VStack(spacing: 0) {
                    HStack(spacing: 14) {
                        Image(systemName: "checkmark").font(.system(size: 14, weight: .semibold)).foregroundStyle(t.green)
                            .frame(width: 36, height: 36).background(t.green.opacity(0.16), in: RoundedRectangle(cornerRadius: 9))
                        VStack(alignment: .leading, spacing: 1) {
                            Text("\(p.preview.total) ready to import").font(.system(size: 17))
                            Text(countsLine(p.preview)).font(.system(size: 16)).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 0)
                    }.padding(.horizontal, 16).padding(.vertical, 12).accessibilityIdentifier("preview-ready")
                    ForEach(groups, id: \.key) { g in
                        Divider().padding(.leading, 66)
                        HStack(spacing: 14) {
                            Image(systemName: "info.circle").font(.system(size: 16)).foregroundStyle(t.textSecondary)
                                .frame(width: 36, height: 36).background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            Text("\(g.value.count) skipped: \(g.key)").font(.system(size: 17))
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 10)
                    }
                }.card(t)
            }
            Spacer(minLength: 0)
            PrimaryButton(title: "Import \(p.preview.total) \(p.preview.total == 1 ? "item" : "items")", busy: false, id: "import-commit") {
                guard let v = app.selected else { return }
                let s = app.session
                Task { await model.commit(p, session: s, vaultId: v.id) }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func sectionLabel(_ s: String) -> some View {
        Text(s).font(.system(size: 14)).foregroundStyle(t.textTertiary).padding(.leading, 16)
    }

    // PI-O61: no live count (the crate has no progress callback yet).
    private func running(_ p: ImportPending) -> some View {
        VStack(spacing: Space.md) {
            Spacer()
            Spinner()
            Text("Importing from \(p.source.name)").font(.system(size: 34, weight: .bold)).tracking(-0.8).multilineTextAlignment(.center)
                .padding(.top, Space.md)
            Text("Encrypting \(p.preview.total) \(p.preview.total == 1 ? "item" : "items"). Keep Pass open.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-progress")
            Text("Everything stays on this iPhone. Nothing is sent anywhere.").font(.system(size: 15)).foregroundStyle(t.textTertiary)
                .multilineTextAlignment(.center).padding(.top, 4)
            Spacer(); Spacer()
        }.padding(.horizontal, 20)
    }

    // PI-O62 / PI-O62b
    private func done(_ d: ImportDone) -> some View {
        let skipped = d.skipped.count
        let title = d.partial ? "Imported most of it" : "\(d.imported) \(d.imported == 1 ? "item" : "items") imported"
        let body: String
        if d.partial { body = "\(d.imported) of \(d.found) imported. The \(skipped) skipped are listed with a reason. Nothing else was changed." }
        else if skipped > 0 { body = "They're encrypted in your vault on this iPhone. The \(skipped) skipped are in the report." }
        else { body = "They're encrypted in your vault on this iPhone." }
        return VStack(spacing: Space.lg) {
            Spacer().frame(height: 60)
            tile(d.partial ? "info.circle" : "checkmark", fill: d.partial ? t.tile : t.green.opacity(0.16), tint: d.partial ? t.text : t.green)
            Text(title).font(.system(size: 34, weight: .bold)).tracking(-0.8).multilineTextAlignment(.center).accessibilityIdentifier("import-done-title")
            Text(body).font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-done-body")
            if skipped > 0 {
                Button { shareReport(d.skipped) } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "arrow.down.to.line").font(.system(size: 18, weight: .light)).foregroundStyle(t.textSecondary).frame(width: 28)
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Skipped items report").font(.system(size: 17))
                            Text("import-report.csv · \(skipped) \(skipped == 1 ? "row" : "rows")").font(.system(size: 14, design: .monospaced)).foregroundStyle(t.textTertiary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").font(.system(size: 13)).foregroundStyle(t.textQuaternary)
                    }.padding(.horizontal, 16).padding(.vertical, 12).card(t)
                }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("skipped-report")
            }
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "trash").font(.system(size: 17, weight: .light)).foregroundStyle(t.textSecondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Delete the export file").font(.system(size: 16, weight: .semibold))
                    Text("\(d.fileName) holds your passwords unencrypted. Delete it from Files.").font(.system(size: 16)).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
            }.padding(14).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("delete-note")
            Spacer()
            PrimaryButton(title: "Open my vault", busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    // PI-O62c
    private func failed(_ s: ImportSource, _ msg: String) -> some View {
        VStack(spacing: Space.lg) {
            Spacer().frame(height: 60)
            tile("info.circle", fill: t.red.opacity(0.16), tint: t.red)
            Text("Nothing was imported").font(.system(size: 34, weight: .bold)).tracking(-0.8).multilineTextAlignment(.center)
            Text(msg).font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-failed-body")
            Spacer()
            PrimaryButton(title: "Choose another file", busy: false, id: "choose-another") {
                #if DEBUG
                if let path = debugFile { Task { await model.load(URL(fileURLWithPath: path), source: s) }; return }
                #endif
                model.picking = s
            }
            TextAction(title: "Pick another source", id: "pick-another") { model.screen = .offer }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func tile(_ icon: String, fill: Color, tint: Color) -> some View {
        Image(systemName: icon).font(.system(size: 40, weight: .light)).foregroundStyle(tint)
            .frame(width: 72, height: 72).background(fill, in: RoundedRectangle(cornerRadius: 22))
    }

    /// import-report.csv: label and reason per skipped item, no field values. Deleted after the share sheet closes.
    private func shareReport(_ skipped: [SkippedItem]) {
        func q(_ s: String) -> String { "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
        let csv = "label,reason\n" + skipped.map { "\(q($0.label)),\(q($0.reason))" }.joined(separator: "\n") + "\n"
        if let u = tempFile("import-report.csv", csv) { shared = SharedFile(url: u) }
    }
}

private extension View {
    func card(_ t: Theme) -> some View {
        background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
}

/// PI-O61 ring: a grey track and a dark arc that turns.
private struct Spinner: View {
    @Environment(\.theme) private var t
    @State private var spin = false
    var body: some View {
        ZStack {
            Circle().stroke(t.cardBorder, lineWidth: 4)
            Circle().trim(from: 0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                .rotationEffect(.degrees(spin ? 360 : 0))
        }.frame(width: 64, height: 64)
        .onAppear { withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { spin = true } }
        .accessibilityLabel("Working")
    }
}

// MARK: local lock (PI-O04, O50..O52, O05..O05c)

struct LocalLockedView: View {
    enum Mode { case face, password, forgotWords, forgotNew, noKey }

    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var mode: Mode = .face
    @State private var alert: LocalLockAlert?
    @State private var password = ""
    @State private var words = Array(repeating: "", count: 12)
    @State private var newPw = ""
    @State private var newAgain = ""
    @State private var reveal = false
    @State private var faceOn = false
    @State private var asked = false
    @FocusState private var pwFocus: Bool
    @FocusState private var wordFocus: Int?

    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.joined(separator: " ") }
    private var wordsComplete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }

    var body: some View {
        Group {
            switch mode {
            case .face, .password: lock
            case .forgotWords: forgotWords
            case .forgotNew: forgotNew
            case .noKey: noKey
            }
        }
        .onAppear {
            faceOn = app.localFaceIdOn()
            #if DEBUG
            NSLog("BB-FACEID-SELFCHECK %@", KeyStore.faceIdSelfCheck())
            NSLog("BB-MKCHECK-SELFCHECK %@", GroupStorage.masterKeySelfCheck())
            if let n = app.debugStageName { applyDebug(n); return }
            #endif
            if !faceOn { mode = .password }
        }
        .task {
            #if DEBUG
            if app.debugStageName != nil { return }
            #endif
            if !asked, faceOn, mode == .face { asked = true; await faceID() }
        }
    }

    #if DEBUG
    private func applyDebug(_ n: String) {
        let demo = ["harbor", "maple", "quiet", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        faceOn = true
        switch n {
        case "lock-face-failed": mode = .face; alert = .faceFailed
        case "lock-face-cancelled": mode = .face; alert = .faceCancelled
        case "lock-face": mode = .face
        case "lock-real-wrong":   // a real throwaway vault in the group container; the demo words are not its words
            if !localExists(storage: GroupStorage.shared) { GroupStorage.seedDebugVault() }
            mode = .forgotWords; words = demo
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { verify() }   // same call the Verify button makes
        case "lock-wrong-words": mode = .forgotWords; words = demo; alert = .wrongWords
        case "lock-no-key": mode = .noKey
        case "lock-new-password": mode = .forgotNew
        default: break
        }
    }
    #endif

    private func faceID() async { alert = await app.localUnlockFaceID() }

    private func unlock() {
        guard !password.isEmpty, !app.busy else { return }
        pwFocus = false
        Task {
            let r = await app.localUnlockPassword(password)
            if let r { alert = r } else if app.stage == .unlocked { password = "" }
        }
    }

    // PI-O04 / O50 / O50b / O51 / O51b
    private var lock: some View {
        VStack(spacing: 0) {
            Spacer().frame(height: 96)
            VStack(spacing: Space.md) {
                HStack(spacing: 10) {
                    Image("PassLogo").resizable().interpolation(.high).frame(width: 44, height: 44)
                        .clipShape(RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
                    VStack(alignment: .center, spacing: 0) {
                        (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent)).font(.system(size: 30, weight: .bold))
                        Text("PASS").font(.system(size: 10, weight: .medium, design: .monospaced)).tracking(2).foregroundStyle(t.textTertiary)
                    }
                }
                Text("Pass is locked").font(.system(size: 36, weight: .bold)).tracking(-0.8)
                HStack(spacing: 8) {
                    OfflinePill()
                    Text("On this iPhone only").font(.system(size: 17)).foregroundStyle(t.textTertiary)
                }
            }
            if let a = alert, mode == .password || a == .faceFailed || a == .faceCancelled || a == .wrongPassword {
                lockAlert(a).padding(.top, Space.xl)
            }
            if mode == .password {
                PwField(label: "Password", text: $password, id: "unlock-password", focus: $pwFocus, reveal: $reveal, onSubmit: unlock)
                    .padding(.top, alert == nil ? Space.xl : Space.lg)
            }
            ErrorLine(text: app.error).padding(.top, Space.md)
            if !pwFocus { Spacer(minLength: 0) }
            VStack(spacing: 6) {
                if mode == .face {
                    IconPrimaryButton(title: alert == nil ? "Unlock with Face ID" : "Try Face ID again", icon: "faceid", busy: app.busy, id: "faceid-unlock") {
                        Task { await faceID() }
                    }
                    TextAction(title: "Use password", id: "use-password") { mode = .password; app.error = nil; pwFocus = true }
                } else {
                    PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: unlock).modifier(DimWhenDisabled()).disabled(password.isEmpty)
                    if faceOn {
                        TextAction(title: "Use Face ID", id: "use-face-id", icon: "faceid") { mode = .face; alert = nil; app.error = nil; Task { await faceID() } }
                    }
                }
                HStack(spacing: 4) {
                    Text("Forgot password?").foregroundStyle(t.textTertiary)
                    Button("Use your master key") { app.error = nil; alert = nil; mode = .forgotWords }
                        .underline().foregroundStyle(t.text).accessibilityIdentifier("forgot-master-key")
                }.font(.system(size: 17)).frame(height: 44)
            }
        }
        .padding(.horizontal, 20).padding(.bottom, 8)
        .onChange(of: mode) { _, m in if m == .password { pwFocus = true } }
    }

    private func lockAlert(_ a: LocalLockAlert) -> some View {
        switch a {
        case .faceFailed: return ToneAlert(danger: true, title: "Face ID didn't recognize you", text: "Nothing was unlocked. Try again, or use your password.", id: "alert-face-failed")
        case .faceCancelled: return ToneAlert(danger: false, title: "You cancelled Face ID", text: "Nothing was unlocked. Try again, or use your password.", id: "alert-face-cancelled")
        case .wrongPassword: return ToneAlert(danger: true, title: "That password doesn't open this vault", text: "Nothing was unlocked. Check it and try again.", id: "alert-wrong-password")
        case .wrongWords: return ToneAlert(danger: true, title: "That master key doesn't open this vault", text: "Check the words against what you wrote down. Nothing was changed, and your password is as it was.", id: "alert-wrong-words")
        }
    }

    // PI-O05 / O05b
    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; wordFocus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        wordFocus = min(i + parts.count, 11)
    }

    private func box(_ i: Int) -> some View {
        HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 18, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(size: 16, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(i == 11 ? .go : .next).focused($wordFocus, equals: i)
                .onSubmit { if i < 11 { wordFocus = i + 1 } else if wordsComplete { verify() } }
                .accessibilityIdentifier("forgot-word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(height: 38)
        .background(wordFocus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(wordFocus == i ? t.accentDeep : t.cardBorder, lineWidth: wordFocus == i ? 1.5 : 0.5))
    }

    /// The core checks the words here (verify only, nothing changes): a miss shows PI-O05b at once, a hit goes on to the
    /// new password. `local_recover` checks them again when the password is set.
    private func verify() {
        guard wordsComplete else { return }
        alert = nil; app.error = nil; wordFocus = nil
        let w = phrase
        Task {
            do {
                let ok = try await Task.detached(priority: .userInitiated) { try localMasterKeyMatches(w) }.value
                NSLog("BB-VERIFY ok=%d", ok ? 1 : 0)
                if ok { mode = .forgotNew } else { alert = .wrongWords }
            } catch { NSLog("BB-VERIFY err %@", "\(error)"); app.error = AppModel.message(error) }
        }
    }

    private var forgotWords: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                LocalHeader(back: "Locked", backId: "forgot-back") { alert = nil; mode = faceOn ? .face : .password }
                ScreenTitle(title: "Recover with your master key", sub: "Enter the 12 words you wrote down when you made this vault.")
                if alert == .wrongWords { lockAlert(.wrongWords) }
                VStack(spacing: 8) {
                    ForEach(0..<4, id: \.self) { r in
                        HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } }
                    }
                }
                ErrorLine(text: app.error)
                IconPrimaryButton(title: "Verify master key", icon: "key", id: "verify-master-key", action: verify)
                    .disabled(!wordsComplete).padding(.top, Space.md)
                TextAction(title: "I don't have it", id: "i-dont-have-it") { mode = .noKey }
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
    }

    // PI-O05c
    private var forgotNew: some View {
        let c = localPasswordCheck(password: newPw)
        let valid = c.ok && newPw == newAgain
        return ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                LocalHeader(back: "Back", backId: "new-back") { mode = .forgotWords }
                ScreenTitle(title: "Set a new password", sub: "Choose a new password for this vault. Your master key is checked when you continue.")
                PwField(label: "New password", text: $newPw, id: "new-password", reveal: $reveal)
                StrengthBar(password: newPw, minLength: Int(c.minLength), score: Int(c.score))
                PwField(label: "Confirm password", placeholder: "Type it again", text: $newAgain, id: "new-password-again", reveal: $reveal)
                if !newAgain.isEmpty && newPw != newAgain { Text("The two passwords don't match.").font(.system(size: 14)).foregroundStyle(t.redText) }
                ErrorLine(text: app.error)
                PrimaryButton(title: "Set new password", busy: app.busy, id: "set-new-password") {
                    guard valid else { return }
                    let w = phrase, p = newPw
                    Task {
                        let r = await app.localRecover(words: w, newPassword: p)
                        if let r { alert = r; mode = .forgotWords } else if app.stage == .unlocked { newPw = ""; newAgain = ""; words = Array(repeating: "", count: 12) }
                    }
                }.modifier(DimWhenDisabled()).disabled(!valid).padding(.top, Space.md)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
    }

    // PI-O52
    private var noKey: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            LocalHeader(back: "Master key", backId: "nokey-back") { mode = .forgotWords }
            ScreenTitle(title: "We can't open this vault without it",
                        sub: "Your password or your master key opens it. Beebeeb never had either, so we can't reset anything.")
            VStack(alignment: .leading, spacing: 8) {
                Text("WHERE TO LOOK").font(.system(size: 14)).foregroundStyle(t.textTertiary).padding(.leading, 16)
                VStack(spacing: 0) {
                    lookRow("pencil", "On paper", "Where you wrote the 12 words", mono: false)
                    Divider().padding(.leading, 58)
                    lookRow("doc", "In Files", "beebeeb-master-key.txt", mono: true)
                }.card(t)
            }
            Spacer()
            PrimaryButton(title: "Try the password again", busy: false, id: "try-password-again") {
                alert = nil; app.error = nil; mode = .password
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func lookRow(_ icon: String, _ title: String, _ sub: String, mono: Bool) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.system(size: 20, weight: .light)).foregroundStyle(t.textSecondary).frame(width: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 17))
                Text(sub).font(mono ? .system(size: 15, design: .monospaced) : .system(size: 16)).foregroundStyle(t.textTertiary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 12)
    }
}
