import BeebeebWide
import SwiftUI
import UniformTypeIdentifiers

// po-i2: first run offline. Welcome (PI-O01), create (PI-K10..K14, PI-B01, PI-O60..O62c), local lock (PI-O04, O50..O52, O05..O05c).
// Copy: the 12 words are "Master key".

// MARK: shared bits

/// "Offline" pill (PI-O04). po-i4 reuses it for the vault header.
struct OfflinePill: View {
    @Environment(\.theme) private var t
    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: "icloud.slash").font(.caption.weight(.medium))
            Text("Offline").font(.footnote.weight(.semibold))
        }
        .foregroundStyle(t.textSecondary)
        .padding(.horizontal, 10).padding(.vertical, 4)
        .background(t.badge, in: Capsule())
        .accessibilityIdentifier("offline-pill")
    }
}

/// Text action under the primary button: system borderless button.
struct TextAction: View {
    @Environment(\.theme) private var t
    let title: String
    var id: String
    var icon: String? = nil
    var color: Color? = nil
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            if let icon { Label(title, systemImage: icon) } else { Text(title) }
        }
        .buttonStyle(.borderless).controlSize(.large).font(.headline).foregroundStyle(color ?? t.text).frame(maxWidth: .infinity, minHeight: 44)
        .accessibilityIdentifier(id)
    }
}

/// Primary button with a leading symbol (Face ID glyph, key): `PrimaryButton` plus a Label.
private struct IconPrimaryButton: View {
    @Environment(\.theme) private var t
    let title: String
    var icon: String
    var busy = false
    var enabled = true
    var id: String
    let action: () -> Void
    /// The drawn key is text-sized (PI-O05): about the label's cap height, growing with the text size.
    @ScaledMetric(relativeTo: .headline) private var keySide: CGFloat = 14
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    HStack(spacing: 8) { ProgressView().tint(t.accentTextOn); Text(title) }
                } else {
                    Group {
                        if icon == "key" {
                            HStack(spacing: 7) {
                                PlainKey().stroke(style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
                                    .frame(width: keySide, height: keySide).accessibilityHidden(true)
                                Text(title)
                            }
                        } else { Label(title, systemImage: icon) }
                    }
                }
            }
        }
        .buttonStyle(MainButtonStyle(busy: busy)).disabled(busy || !enabled).accessibilityLabel(title).accessibilityIdentifier(id)
    }
}

/// The step line of the local setup flow ("1 of 6  Master key") as content under the system navigation bar.
struct LocalHeader: View {
    var lit: Int? = nil
    var name = ""
    var total = 6
    var body: some View {
        if let lit { StepProgress(step: lit, total: total, name: name).accessibilityIdentifier("step-bar") }
    }
}

/// System navigation bar with a toolbar back button (id `backId`), plus a left-edge swipe that does the same,
/// because these steps are switched by state, not pushed.
struct LocalNav: ViewModifier {
    let back: String
    let backId: String
    let action: () -> Void
    func body(content: Content) -> some View {
        NavigationStack {
            content
                .overlay(alignment: .leading) {
                    Color.clear.frame(width: 18).contentShape(Rectangle())
                        .gesture(DragGesture(minimumDistance: 24).onEnded { if $0.translation.width > 60 { action() } })
                }
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(back, systemImage: "chevron.left", action: action).accessibilityIdentifier(backId)
                    }
                }
        }
    }
}

extension View {
    func localNav(back: String, id: String, action: @escaping () -> Void) -> some View {
        modifier(LocalNav(back: back, backId: id, action: action))
    }

    /// `localNav`, or, with no `back` (a step after which there is no way back, such as a new account's words), the same
    /// system bar without a back button.
    @ViewBuilder func localNav(back: String?, id: String, action: @escaping () -> Void) -> some View {
        if let back { localNav(back: back, id: id, action: action) }
        else { NavigationStack { navigationBarTitleDisplayMode(.inline).navigationBarBackButtonHidden(true) } }
    }
}

struct ScreenTitle: View {
    @Environment(\.theme) private var t
    let title: String
    var sub: String? = nil
    var center = false
    /// PI-K10 sets its intro in the primary text colour.
    var subPrimary = false
    var body: some View {
        VStack(alignment: center ? .center : .leading, spacing: Space.md) {
            Text(title).font(.largeTitle.weight(.bold)).tracking(-0.8)
                .multilineTextAlignment(center ? .center : .leading)
                .lineLimit(nil).fixedSize(horizontal: false, vertical: true)
            if let sub {
                Text(sub).font(.body).foregroundStyle(subPrimary ? t.text : t.textSecondary)
                    .multilineTextAlignment(center ? .center : .leading)
                    .fixedSize(horizontal: false, vertical: true)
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
    var small = false
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: danger ? "exclamationmark.circle" : "info.circle").font(.body)
                .foregroundStyle(danger ? t.red : t.textSecondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font((small ? Font.footnote : .callout).weight(.semibold))
                Text(text).font(small ? .footnote : .callout).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(danger ? t.red.opacity(0.14) : t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// Password field with an eye and an optional outer focus binding.
private struct PwField: View {
    @Environment(\.theme) private var t
    let label: String
    var placeholder = ""
    @Binding var text: String
    var id: String
    var focus: FocusState<Bool>.Binding? = nil
    @Binding var reveal: Bool
    var eye = true
    var onSubmit: () -> Void = {}
    @FocusState private var ownFocus: Bool

    var body: some View {
        let f = focus ?? $ownFocus
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 10) {
                Image(systemName: "lock").foregroundStyle(t.textTertiary).frame(width: 18)
                Group {
                    if reveal { TextField(placeholder, text: $text) } else { SecureField(placeholder, text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .focused(f).accessibilityLabel(label).accessibilityIdentifier(id).submitLabel(.next).onSubmit(onSubmit)
                if eye { eyeButton(f) }
            }
            .font(.body)
            .padding(.horizontal, 14).frame(minHeight: 46)
            .background(f.wrappedValue ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(f.wrappedValue ? t.accentDeep : t.cardBorder, lineWidth: f.wrappedValue ? 1.5 : 0.5))
        }
    }

    private func eyeButton(_ f: FocusState<Bool>.Binding) -> some View {
        Button {
            let typing = f.wrappedValue
            reveal.toggle()
            // Another field takes its place; the keyboard goes along.
            if typing { Task { @MainActor in f.wrappedValue = true } }
        } label: {
            Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary).frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel(reveal ? "Hide password" : "Show password").accessibilityIdentifier("\(id)-reveal")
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
                .font(.footnote).foregroundStyle(t.textSecondary).fixedSize()
        }.accessibilityIdentifier("strength")
    }
}

/// Copy and Save as file: as wide as their words.
private struct OutlineButton: View {
    @Environment(\.theme) private var t
    let title: String
    var systemImage: String
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: systemImage).font(.subheadline.weight(.medium))
                Text(title).font(.headline)
            }
            .foregroundStyle(t.text)
            .padding(.horizontal, 14).frame(maxWidth: .infinity, minHeight: 36)
            .background(t.surface, in: RoundedRectangle(cornerRadius: Radius.lg))
            .overlay(RoundedRectangle(cornerRadius: Radius.lg).stroke(t.cardBorder, lineWidth: 1))
            .contentShape(RoundedRectangle(cornerRadius: Radius.lg))
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }
}

private struct WordCell: View {
    @Environment(\.theme) private var t
    let n: Int
    let word: String
    var body: some View {
        HStack(spacing: 8) {
            Text("\(n)").font(.system(.caption, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize().frame(minWidth: 18, alignment: .trailing)
            Text(word).font(.system(.footnote, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10).frame(minHeight: 38)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityElement(children: .ignore).accessibilityLabel(word).accessibilityIdentifier("word-cell-\(n)")
        .privacySensitive()
    }
}

struct ShareFileSheet: UIViewControllerRepresentable {
    let url: URL
    let done: () -> Void
    func makeUIViewController(context: Context) -> UIActivityViewController {
        let c = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        c.completionWithItemsHandler = { _, _, _, _ in done() }
        return c
    }
    func updateUIViewController(_ c: UIActivityViewController, context: Context) {}
}

struct SharedFile: Identifiable { let id = UUID(); let url: URL }

/// Files that hold secrets and are handed to the share sheet; swept from the temp folder at every launch.
enum SecretFile {
    static let leftoverNames = ["beebeeb-master-key.txt", "import-report.csv", "beebeeb-pass.bbpass-backup", "beebeeb-pass-backup.bbpass"]

    /// Folders with a private copy of a picked file or of a backup from iCloud, or with an export; each has a random end.
    static let leftoverPrefixes = ["open-backup-", "backup-open-", "backup-export-"]

    /// Writes `text` into `dir` (default: the temp folder) with complete file protection; returns its URL.
    static func write(_ name: String, _ text: String, in dir: URL = FileManager.default.temporaryDirectory) -> URL? {
        let u = dir.appendingPathComponent(name)
        do { try Data(text.utf8).write(to: u, options: [.atomic, .completeFileProtection]); return u } catch { return nil }
    }

    /// Deletes the known leftovers from `dir`. Called once at launch, before the first screen.
    static func sweepLeftovers(in dir: URL = FileManager.default.temporaryDirectory) {
        for n in leftoverNames { try? FileManager.default.removeItem(at: dir.appendingPathComponent(n)) }
        let all = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        for u in all where leftoverPrefixes.contains(where: u.lastPathComponent.hasPrefix) { try? FileManager.default.removeItem(at: u) }
    }
}

func tempFile(_ name: String, _ text: String) -> URL? { SecretFile.write(name, text) }

// MARK: Welcome (PI-O01, PI-B04; with a backup in iCloud PI-B05, PI-B05b)

struct WelcomeView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ObservedObject private var backup = BackupEngine.shared
    @ObservedObject private var choice = WelcomeBackups.shared
    /// Something here was tapped: a list that arrives later no longer changes this screen.
    @State private var tapped = false

    private func row(_ icon: String, _ title: String, _ sub: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.title3.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.body)
                Text(sub).font(.callout).foregroundStyle(t.textTertiary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 12)
    }

    var body: some View {
        // Welcome is up and usable at once; it changes only when iCloud answers with a backup.
        // A ZStack, not a Group: the look for backups must not start over when the screen changes.
        ZStack {
            if !tapped, !choice.declined, !backup.found.isEmpty { BackupFoundView(files: backup.found) } else { welcome }
        }
        .task {
            await backup.lookForBackups()
            // After a reinstall the first answer can be empty or late, and a late first answer posts nothing.
            for seconds in [10, 20, 40] where backup.found.isEmpty {
                do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
                await backup.lookForBackups()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: BackupPlaces.changed).receive(on: DispatchQueue.main)) { _ in
            Task { await backup.lookForBackups() }
        }
    }

    private var welcome: some View {
        ByWindow { blockPage } phone: { phonePage }
    }

    private var sign: some View { Wordmark() }

    private var titleText: some View {
        Text("Welcome to Pass").font(.largeTitle.weight(.bold)).tracking(-1)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var leadText: some View {
        Text("Passwords, notes and keys, in one vault.").font(.body).foregroundStyle(t.textSecondary)
    }

    private var facts: some View {
        VStack(spacing: 0) {
            row("lock", "Encrypted on this \(BBDevice.word)", "Beebeeb can't read it.")
            Divider().padding(.leading, 58)
            row("icloud.slash", "No account needed", "Use Pass offline, on this \(BBDevice.word).")
            Divider().padding(.leading, 58)
            row("person.2", "Sync is optional", "Sign in to a Beebeeb account to sync.")
        }
        .card(t)
    }

    private var actions: some View {
        VStack(spacing: 6) {
            // The two first-run choices say what they make. "Create a Beebeeb account" makes the account
            // right away; "Use offline (no account)" makes only the master key and a password.
            PrimaryButton(title: "Create a Beebeeb account", busy: false, id: "welcome-create-account") { tapped = true; app.startSignUp() }
            GlassButton(title: "Use offline (no account)", id: "use-offline") { tapped = true; app.startLocalSetup() }
            GlassButton(title: "Sign in", id: "welcome-sign-in") { tapped = true; app.showSignIn = true }
            TextAction(title: "Open a backup", id: "welcome-open-backup", color: t.textSecondary) {
                tapped = true
                OpenBackup.shared.pickFile()
            }
            ErrorLine(text: app.error)
        }
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            sign.blockPart(.head)
            titleText.blockPart(.head)
            leadText.blockPart(.head)
            facts.blockPart(.aside)
            actions
        }
    }

    private var phonePage: some View {
        FitOrScroll { VStack(alignment: .leading, spacing: 0) {
            sign.padding(.top, Space.xl)
            Spacer().frame(height: 72)
            titleText
            leadText.padding(.top, Space.md)
            facts.padding(.top, Space.lg)
            Spacer()
            actions
        }.padding(.horizontal, 20).padding(.bottom, 12) }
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
        case .password: LocalPasswordView()
        case .faceId: FaceIdOfferView(local: true)
        case .autofill: AutoFillOfferView(local: true)
        case .backup: BackupAskView()
        case .importFiles: ImportView(entry: .setup)
        }
    }
}

/// PI-K10: the 12 words and the saved tick. No Later, no skip, no re-typing.
/// "Create a Beebeeb account" reuses it for the new account's master key, right after the password step: `words`, `step`,
/// `total`, `sub` and `onSaved` then come from the sign-up, and `back` is nil (the account exists, there is no way back).
struct LocalMasterKeyView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var sizeCategory
    var words: [String]? = nil
    /// Nil hides the step line (the words shown outside setup).
    var step: Int? = 1
    var total = 6
    var sub = String(localized: "Your master key: 12 words. Your password only unlocks it on this device. Anyone with these words can open your vault; without them, a forgotten password means the data is gone. Beebeeb can't recover it.")
    var back: String? = String(localized: "Welcome")
    var onBack: (() -> Void)? = nil
    var onSaved: (() -> Void)? = nil
    var accountError: String? = nil
    @State private var saved = false
    @State private var copied = false
    @State private var exporting = false
    @State private var kit = KitDocument(text: "")
    /// Outside setup: a password AutoFill kept during Go offline that this vault cannot open.
    @State private var locked: String?

    private var shown: [String] { words ?? app.localWords }
    private var text: String { shown.joined(separator: " ") }

    private func copy() {
        // Gone from the clipboard after 60 s, and never handed to other devices.
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: text]],
                                      options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = true
    }

    @State private var notSaved = false
    private func save() {
        let body = "Beebeeb master key\n\n" + shown.enumerated().map { "\($0.offset + 1). \($0.element)" }.joined(separator: "\n")
            + "\n\nAnyone with these words can open your vault. Keep this file somewhere safe, outside Beebeeb.\n"
        // Handed to the system file exporter: the person picks where it goes. Never written by the app, never logged.
        kit = KitDocument(text: body); exporting = true
    }

    private var copyButton: some View {
        OutlineButton(title: copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "square.on.square", id: "master-copy", action: copy)
    }
    private var saveButton: some View {
        OutlineButton(title: "Save as file", systemImage: "arrow.down.to.line", id: "master-save", action: save)
    }

    var body: some View {
        ByWindow { blockPage } phone: { phonePage }
            .fileExporter(isPresented: $exporting, document: kit, contentType: .plainText, defaultFilename: "beebeeb-master-key") { r in
                kit = KitDocument(text: "")
                if case .failure = r { notSaved = true }
            }
            .alert("The file was not saved", isPresented: $notSaved) {
                Button("OK", role: .cancel) {}
            } message: { Text("Choose another place, or write the 12 words down.") }
            .task { if step == nil { locked = await app.lockedInCopyNote() } }
    }

    private var header: some View { LocalHeader(lit: step, name: "Master key", total: total) }

    private var titleView: some View {
        ScreenTitle(title: "Your master key", sub: sub, subPrimary: true)
    }

    private var wordsGrid: some View {
        // Three columns as in PI-K10; fewer at larger text so a word is never cut off, as in Settings.
        let cols = WordsGrid.columns(sizeCategory)
        return Grid(horizontalSpacing: 8, verticalSpacing: 8) {
            ForEach(Array(stride(from: 0, to: shown.count, by: cols)), id: \.self) { r in
                GridRow {
                    ForEach(r..<min(r + cols, shown.count), id: \.self) { i in WordCell(n: i + 1, word: shown[i]) }
                }
            }
        }
    }

    private var fileButtons: some View {
        // Compact and side by side as in PI-K10; stacked full width when the text size no longer fits.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                copyButton.fixedSize(); saveButton.fixedSize()
                Spacer(minLength: 0)
            }
            VStack(spacing: 10) { copyButton; saveButton }
        }
    }

    @ViewBuilder private var notes: some View {
        Text("Write them on paper. Don't screenshot them or send them.").font(.footnote).foregroundStyle(t.textSecondary)
        Text("You can show these again in Settings > Master key, and they are kept in the Beebeeb Pass entry at the top of your vault.")
            .font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("master-settings-line")
        if let locked {
            Text(verbatim: locked).font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("master-locked")
        }
    }

    private var savedToggle: some View {
        Toggle(isOn: $saved) { Text("I have saved my master key somewhere safe, outside Beebeeb.").font(.footnote).multilineTextAlignment(.leading) }
            .toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("master-saved")
    }

    private var errorLine: some View { ErrorLine(text: onSaved == nil ? app.error : accountError) }

    private var continueButton: some View {
        PrimaryButton(title: "Continue", busy: false, id: "master-continue") { if let onSaved { onSaved() } else { app.localMasterSaved() } }
            .disabled(!saved)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: back.map { ($0, { if let onBack { onBack() } else { app.cancelLocalSetup() } }) }) {
            header.blockPart(.head)
            titleView.blockPart(.head)
            wordsGrid
            fileButtons
            notes
            savedToggle
            errorLine
            continueButton
        }
    }

    private var phonePage: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                header
                titleView
                wordsGrid
                fileButtons
                notes
                savedToggle
                errorLine
            }
            .padding(.horizontal, 20).padding(.bottom, 12)
        }
        .safeAreaInset(edge: .bottom) {
            continueButton
                .padding(.horizontal, 20).padding(.bottom, 12)
        }
        .localNav(back: back, id: "master-back") { if let onBack { onBack() } else { app.cancelLocalSetup() } }
    }
}

/// The master-key copy as a plain text document for `.fileExporter`.
struct KitDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.plainText] }
    var text: String
    init(text: String) { self.text = text }
    init(configuration: ReadConfiguration) throws { text = String(decoding: configuration.file.regularFileContents ?? Data(), as: UTF8.self) }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: Data(text.utf8)) }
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
        ByWindow { blockPage(c: c, minLen: minLen) } phone: { phonePage(c: c, minLen: minLen) }
            .onAppear { focused = true }
    }

    private func strengthBar(c: PasswordCheckFfi, minLen: Int) -> some View {
        StrengthBar(password: pw, minLength: minLen, score: Int(c.score))
    }

    private func hint(minLen: Int) -> some View {
        Text(pw.count < minLen ? "Mix upper and lowercase, and add a number or symbol."
             : "Beebeeb can't reset it: there's no account behind this vault. If you forget it, only your master key opens it.")
            .font(.subheadline).foregroundStyle(t.textTertiary).accessibilityIdentifier("password-hint")
    }

    private func blockPage(c: PasswordCheckFfi, minLen: Int) -> some View {
        PassBlock(ground: t.surface, back: (label: "Master key", go: { app.localSetupBack(to: .master) })) {
            LocalHeader(lit: 2, name: "Password").blockPart(.head)
            ScreenTitle(title: "Choose a password for this device", sub: "Your password only unlocks your master key on this device.").blockPart(.head)
            PwField(label: "Password", text: $pw, id: "local-password", focus: $focused, reveal: $reveal)
            strengthBar(c: c, minLen: minLen)
            PwField(label: "Confirm password", placeholder: "Type it again", text: $again, id: "local-password-again", reveal: $reveal, onSubmit: go)
            if !again.isEmpty && pw != again {
                Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText)
            }
            hint(minLen: minLen)
            ErrorLine(text: app.error)
            PrimaryButton(title: "Continue", busy: app.busy, id: "password-continue", action: go).disabled(!valid)
        }
    }

    private func phonePage(c: PasswordCheckFfi, minLen: Int) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                LocalHeader(lit: 2, name: "Password")
                ScreenTitle(title: "Choose a password for this device", sub: "Your password only unlocks your master key on this device.")
                PwField(label: "Password", text: $pw, id: "local-password", focus: $focused, reveal: $reveal)
                strengthBar(c: c, minLen: minLen)
                PwField(label: "Confirm password", placeholder: "Type it again", text: $again, id: "local-password-again", reveal: $reveal, onSubmit: go)
                if !again.isEmpty && pw != again {
                    Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText)
                }
                hint(minLen: minLen)
                ErrorLine(text: app.error)
                PrimaryButton(title: "Continue", busy: app.busy, id: "password-continue", action: go).disabled(!valid).padding(.top, Space.md)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .localNav(back: "Master key", id: "password-back") { app.localSetupBack(to: .master) }
    }
}

extension View {
    func card(_ t: Theme) -> some View {
        background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
}

// MARK: local lock (PI-O04, O50..O52, O05..O05c)

struct LocalLockedView: View {
    enum Mode { case face, password, forgotWords, forgotNew, noKey }

    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var mode: Mode = .face
    @State private var alert: LocalLockAlert?
    @State private var password = ""
    @State private var words = Array(repeating: "", count: 12)
    @State private var newPw = ""
    @State private var newAgain = ""
    @State private var reveal = false
    @State private var faceOn = false
    @State private var asked = false
    @State private var erasing = false
    @State private var eraseTyped = ""
    @State private var eraseBusy = false
    @State private var eraseError: String?
    @State private var askCopies = false
    @State private var deleteFailed = false
    @ObservedObject private var backup = BackupEngine.shared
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
            // Runs again at every change of `mode`: only the first page is chosen here.
            if !faceOn, mode == .face { mode = .password }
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
        case "lock-forgot-words": mode = .forgotWords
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
        ByWindow { lockBlock } phone: { lockPhone }
            .onChange(of: mode) { _, m in if m == .password { pwFocus = true } }
    }

    private var lockSign: some View {
        HStack(spacing: 10) {
            Image("PassLogo").resizable().interpolation(.high).frame(width: 44, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
            VStack(alignment: .center, spacing: 0) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent)).font(.title.weight(.bold))
                    .lineLimit(1).minimumScaleFactor(0.5)   // the logo: never broken over two lines
                Text("PASS").font(.system(.caption2, design: .monospaced).weight(.medium)).tracking(2).foregroundStyle(t.textTertiary)
            }
        }
    }

    private var lockTitle: some View {
        Text("Pass is locked").font(.largeTitle.weight(.bold)).tracking(-0.8)
            .multilineTextAlignment(.center)
    }

    private var lockPlace: some View {
        AdaptiveStack(spacing: 8) {
            OfflinePill()
            Text(BackupCopy.placeNow(backup)).font(.body).foregroundStyle(t.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var lockAlertView: some View {
        if let a = alert, mode == .password || a == .faceFailed || a == .faceCancelled || a == .wrongPassword {
            lockAlert(a)
        }
    }

    private var lockActions: some View {
        VStack(spacing: 6) {
            if mode == .face {
                IconPrimaryButton(title: alert == nil ? "Unlock with \(Biometry.word)" : "Try \(Biometry.word) again", icon: Biometry.symbol, busy: app.busy, id: "faceid-unlock") {
                    Task { await faceID() }
                }
                TextAction(title: "Use password", id: "use-password") { mode = .password; app.error = nil; pwFocus = true }
            } else {
                PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: unlock).disabled(password.isEmpty)
                if faceOn {
                    TextAction(title: "Use \(Biometry.word)", id: "use-face-id", icon: Biometry.symbol) { mode = .face; alert = nil; app.error = nil; Task { await faceID() } }
                }
            }
            AdaptiveStack(spacing: 4) {
                Text("Forgot password?").foregroundStyle(t.textTertiary)
                    .fixedSize(horizontal: false, vertical: true)
                Button { app.error = nil; alert = nil; mode = .forgotWords } label: {
                    Text("Use your master key").underline().fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(t.text).accessibilityIdentifier("forgot-master-key")
            }.font(.body).frame(minHeight: 44)
        }
    }

    private var lockBlock: some View {
        PassBlock(ground: t.surface) {
            lockSign.blockPart(.head).blockCentred()
            lockTitle.blockPart(.head).blockCentred()
            lockPlace.blockPart(.head).blockCentred()
            lockAlertView
            if mode == .password {
                PwField(label: "Password", text: $password, id: "unlock-password", focus: $pwFocus, reveal: $reveal, onSubmit: unlock)
            }
            ErrorLine(text: app.error)
            lockActions
        }
    }

    private var lockPhone: some View {
        FillOrScroll { VStack(spacing: 0) {
            Color.clear.frame(height: typeSize.isAccessibilitySize ? 24 : 96)
            VStack(spacing: Space.md) {
                lockSign
                lockTitle
                lockPlace
            }
            lockAlertView.padding(.top, Space.xl)
            if mode == .password {
                PwField(label: "Password", text: $password, id: "unlock-password", focus: $pwFocus, reveal: $reveal, onSubmit: unlock)
                    .padding(.top, alert == nil ? Space.xl : Space.lg)
            }
            ErrorLine(text: app.error).padding(.top, Space.md)
            if !pwFocus { Spacer(minLength: 0) }
            lockActions
            // With the keyboard up the content starts at the top.
            if pwFocus { Spacer(minLength: 0) }
        }
        .padding(.horizontal, 20).padding(.bottom, 8) }
        .scrollDismissesKeyboard(.interactively)
    }

    private func lockAlert(_ a: LocalLockAlert) -> some View {
        switch a {
        case .faceFailed: return ToneAlert(danger: true, title: "\(Biometry.word) didn't recognize you", text: "Nothing was unlocked. Try again, or use your password.", id: "alert-face-failed")
        case .faceCancelled: return ToneAlert(danger: false, title: "You cancelled \(Biometry.word)", text: "Nothing was unlocked. Try again, or use your password.", id: "alert-face-cancelled")
        case .wrongPassword: return ToneAlert(danger: true, title: "That password doesn't open this vault", text: "Nothing was unlocked. Check it and try again.", id: "alert-wrong-password")
        case .wrongWords: return ToneAlert(danger: true, title: "That master key doesn't open this vault", text: "Check the words against what you wrote down. Nothing was changed, and your password is as it was.", id: "alert-wrong-words", small: true)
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

    private func phoneBox(_ i: Int) -> some View {
        HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(.caption, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize().frame(minWidth: 18, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(.footnote, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(i == 11 ? .go : .next).focused($wordFocus, equals: i)
                .onSubmit { if i < 11 { wordFocus = i + 1 } else if wordsComplete { verify() } }
                .accessibilityLabel("Word \(i + 1)")
                .accessibilityIdentifier("forgot-word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(minHeight: 38)
        .background(wordFocus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(wordFocus == i ? t.accentDeep : t.cardBorder, lineWidth: wordFocus == i ? 1.5 : 0.5))
        .contentShape(Rectangle()).onTapGesture { wordFocus = i }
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
                if ok { mode = .forgotNew } else { alert = .wrongWords }
            } catch { app.error = AppModel.message(error) }
        }
    }

    private var forgotWords: some View {
        ByWindow { wordsBlock } phone: { wordsPhone }
    }

    private var wordsGrid: some View {
        let cols = typeSize.isAccessibilitySize ? 1 : 3   // one a row at the largest text sizes: a word fits its box
        return VStack(spacing: 8) {
            ForEach(0..<12 / cols, id: \.self) { r in
                HStack(spacing: 8) { ForEach(0..<cols, id: \.self) { c in phoneBox(r * cols + c) } }
            }
        }
    }

    private var wordsTitle: some View {
        ScreenTitle(title: "Recover with your master key", sub: "Enter the 12 words you wrote down when you made this vault.", subPrimary: true)
    }

    private var verifyButton: some View {
        IconPrimaryButton(title: "Verify master key", icon: "key", enabled: wordsComplete, id: "verify-master-key", action: verify)
    }

    private var wordsBlock: some View {
        PassBlock(ground: t.surface, back: (label: "Locked", go: { alert = nil; mode = faceOn ? .face : .password })) {
            wordsTitle.blockPart(.head)
            if alert == .wrongWords { lockAlert(.wrongWords) }
            wordsGrid
            ErrorLine(text: app.error)
            verifyButton
            TextAction(title: "I don't have it", id: "i-dont-have-it") { mode = .noKey }
        }
    }

    private var wordsPhone: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                wordsTitle
                if alert == .wrongWords { lockAlert(.wrongWords) }
                wordsGrid
                ErrorLine(text: app.error)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) {
                verifyButton
                if wordFocus == nil { TextAction(title: "I don't have it", id: "i-dont-have-it") { mode = .noKey } }
            }.padding(.horizontal, 20).padding(.bottom, 8)
        }
        .localNav(back: "Locked", id: "forgot-back") { alert = nil; mode = faceOn ? .face : .password }
    }

    // PI-O05c
    private var forgotNew: some View {
        let c = localPasswordCheck(password: newPw)
        let valid = c.ok && newPw == newAgain
        return ByWindow { newBlock(c: c, valid: valid) } phone: { newPhone(c: c, valid: valid) }
    }

    private var newTitle: some View {
        ScreenTitle(title: "Set a new password", sub: "Your master key was verified. Choose a new password for this vault.")
    }

    private func setButton(valid: Bool) -> some View {
        PrimaryButton(title: "Set new password", busy: app.busy, id: "set-new-password") {
            guard valid else { return }
            let w = phrase, p = newPw
            Task {
                let r = await app.localRecover(words: w, newPassword: p)
                if let r { alert = r; mode = .forgotWords } else if app.stage == .unlocked { newPw = ""; newAgain = ""; words = Array(repeating: "", count: 12) }
            }
        }.disabled(!valid)
    }

    private func newBlock(c: PasswordCheckFfi, valid: Bool) -> some View {
        PassBlock(ground: t.surface, back: (label: "Back", go: { mode = .forgotWords })) {
            newTitle.blockPart(.head)
            PwField(label: "New password", text: $newPw, id: "new-password", reveal: $reveal)
            StrengthBar(password: newPw, minLength: Int(c.minLength), score: Int(c.score))
            PwField(label: "Confirm password", placeholder: "Type it again", text: $newAgain, id: "new-password-again", reveal: $reveal, eye: false)
            if !newAgain.isEmpty && newPw != newAgain { Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText) }
            ErrorLine(text: app.error)
            setButton(valid: valid)
        }
    }

    private func newPhone(c: PasswordCheckFfi, valid: Bool) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                newTitle
                PwField(label: "New password", text: $newPw, id: "new-password", reveal: $reveal)
                StrengthBar(password: newPw, minLength: Int(c.minLength), score: Int(c.score))
                PwField(label: "Confirm password", placeholder: "Type it again", text: $newAgain, id: "new-password-again", reveal: $reveal, eye: false)
                if !newAgain.isEmpty && newPw != newAgain { Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText) }
                ErrorLine(text: app.error)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            setButton(valid: valid).padding(.horizontal, 20).padding(.bottom, 8)
        }
        .localNav(back: "Back", id: "new-back") { mode = .forgotWords }
    }

    // PI-O52
    private var noKey: some View {
        ByWindow { noKeyBlock } phone: { noKeyPhone }
            .sheet(isPresented: $erasing) { eraseSheet }
    }

    private var noKeyTitle: some View {
        ScreenTitle(title: "We can't open this vault without it",
                    sub: "Your password or your master key opens it. Beebeeb never had either, so we can't reset anything.")
    }

    private var lookCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("WHERE TO LOOK").font(.footnote).foregroundStyle(t.textTertiary).padding(.leading, 16)
            VStack(spacing: 0) {
                lookRow("pencil", "On paper", "Where you wrote the 12 words", mono: false)
                Divider().padding(.leading, 58)
                lookRow("doc", "In Files", "beebeeb-master-key.txt", mono: true)
            }.card(t)
        }
    }

    private var noKeyActions: some View {
        VStack(spacing: 4) {
            PrimaryButton(title: "Try the password again", busy: false, id: "try-password-again") {
                alert = nil; app.error = nil; mode = .password
            }
            Button { eraseTyped = ""; eraseError = nil; erasing = true } label: {
                Text("Erase this vault and start over").font(.headline).foregroundStyle(t.redText)
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.borderless).accessibilityIdentifier("erase-vault-start")
        }
    }

    private var noKeyBlock: some View {
        PassBlock(ground: t.surface, back: (label: "Master key", go: { mode = .forgotWords })) {
            noKeyTitle.blockPart(.head)
            lookCard.blockPart(.aside)
            noKeyActions
        }
    }

    private var noKeyPhone: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                noKeyTitle
                lookCard
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .safeAreaInset(edge: .bottom) {
            noKeyActions.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .localNav(back: "Master key", id: "nokey-back") { mode = .forgotWords }
    }

    /// Typed-word confirmation for erasing the offline vault from the lock screen. No words needed: anyone holding the
    /// phone can already delete the app.
    private var eraseSheet: some View {
        NavigationStack {
            Form {
                Section {
                    Text("This deletes every item in this vault from this \(BBDevice.word). It cannot be undone. Backups you exported stay, and still open with their password or words.")
                    // Not once the erase runs: the choice is made, and without the vault the engine can't compare any more.
                    if !eraseBusy, let line = eraseBackupLine { Text(verbatim: line).accessibilityIdentifier("erase-vault-copies") }
                }
                Section {
                    TextField("ERASE", text: $eraseTyped).autocorrectionDisabled().textInputAutocapitalization(.characters)
                        .accessibilityIdentifier("erase-vault-typed")
                } header: { Text("Type ERASE to confirm") }
                if let e = eraseError { Section { ErrorLine(text: e) } }
                Section {
                    Button(role: .destructive) { askCopies = true } label: {
                        HStack(spacing: 8) {
                            if eraseBusy { ProgressView() }
                            Text("Erase this vault")
                        }.frame(maxWidth: .infinity).redWords(busy: eraseBusy)
                    }
                    .disabled(eraseTyped.trimmingCharacters(in: .whitespaces) != "ERASE" || eraseBusy)
                    .accessibilityIdentifier("erase-vault-confirm")
                }
            }
            // Without copies this answers "keep" at once; Cancel erases nothing.
            .deleteCopiesAsk(isPresented: $askCopies) { eraseVault(deleteCopies: $0) }
            .backupDeleteFailed(isPresented: $deleteFailed, then: erased)
            .task { await backup.check() }
            .navigationTitle("Erase this vault?").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { erasing = false }.disabled(eraseBusy) } }
        }
        .interactiveDismissDisabled(eraseBusy)
    }

    private var eraseBackupLine: String? {
        switch backup.inCloud {
        case .nothing: return nil
        case .waiting: return BackupCopy.waiting
        case .outdated(let date): return BackupCopy.outdated(date) + " " + String(localized: "It stays unless you choose to delete it in the next step.")
        case .current: return String(localized: "The backup in iCloud stays unless you choose to delete it in the next step. It opens with your 12 words.")
        }
    }

    private func erased() {
        erasing = false
        eraseBusy = false
        app.didRemoveLocalVault()
    }

    /// The vault goes first, the copies after: a failed erase keeps every copy.
    private func eraseVault(deleteCopies: Bool) {
        guard !eraseBusy, eraseTyped.trimmingCharacters(in: .whitespaces) == "ERASE" else { return }
        eraseBusy = true; eraseError = nil
        Task {
            do {
                try await Task.detached { try localEraseFromDevice(storage: GroupStorage.shared) }.value
                KeyStore().localFaceIdDisable()
                await backup.vaultGone(deleteCopies: deleteCopies)
                // The sheet stays busy behind the alert: there is no vault any more to go back to.
                if deleteCopies, backup.hasCopies { deleteFailed = true } else { erased() }
            } catch {
                // Running it again finishes the job; the Face ID secret stays until the vault is really gone.
                eraseError = String(localized: "Could not erase the vault. Try again.")
                eraseBusy = false
            }
        }
    }

    private func lookRow(_ icon: String, _ title: String, _ sub: String, mono: Bool) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.title3.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.body)
                Text(sub).font(mono ? .system(.subheadline, design: .monospaced) : .callout).foregroundStyle(t.textTertiary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 12)
    }
}

/// The plain key PI-O05 draws on Verify master key: a ring bow, a shaft up to the right and one tooth.
private struct PlainKey: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        let c = CGPoint(x: r.minX + r.width * 0.28, y: r.maxY - r.height * 0.28), rad = r.width * 0.2
        p.addEllipse(in: CGRect(x: c.x - rad, y: c.y - rad, width: rad * 2, height: rad * 2))
        let d = rad / 2.0.squareRoot()
        let a = CGPoint(x: c.x + d, y: c.y - d), b = CGPoint(x: r.maxX - r.width * 0.06, y: r.minY + r.height * 0.06)
        p.move(to: a); p.addLine(to: b)
        let t1 = CGPoint(x: a.x + (b.x - a.x) * 0.72, y: a.y + (b.y - a.y) * 0.72)
        p.move(to: t1); p.addLine(to: CGPoint(x: t1.x + r.width * 0.13, y: t1.y + r.width * 0.13))
        return p
    }
}
