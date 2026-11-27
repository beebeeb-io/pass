import SwiftUI

/// "Turn on sync" (po-i6). Sign-in steps follow PI-A03/A18/A19/A26/A27; the other steps are not drawn yet and
/// borrow the nearest frames' layout (PI-A23 phrase, PI-A58 list card, PI-A43/A44 progress and done).
/// Used as a sheet from Settings (replaces `TurnOnSyncStub`) and as the Resume cover at launch (`upgradeResumeHost`).
struct TurnOnSyncSheet: View {
    @EnvironmentObject var app: AppModel
    var resuming = false
    var body: some View { UpgradeFlow(app: app, resuming: resuming) }
}

extension View {
    /// Attach once at the app root: offers Resume when an unfinished upgrade is found in the offline vault.
    func upgradeResumeHost() -> some View { modifier(UpgradeResumeHost()) }
}

private struct UpgradeResumeHost: ViewModifier {
    @EnvironmentObject var app: AppModel
    func body(content: Content) -> some View {
        content
        #if DEBUG
        .task { await UpgradeDebugSeed.runIfRequested() }
        #endif
        .fullScreenCover(isPresented: $app.upgradeResume) { Themed { TurnOnSyncSheet(resuming: app.session.upgradePending()) }.environmentObject(app) }
    }
}

private struct UpgradeFlow: View {
    @StateObject private var m: UpgradeModel
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss

    init(app: AppModel, resuming: Bool) { _m = StateObject(wrappedValue: UpgradeModel(app: app, resuming: resuming)) }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) { stepView }
                .padding(.horizontal, 20).padding(.bottom, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(t.surface.ignoresSafeArea())
                .navigationBarTitleDisplayMode(.inline)
        }
        // The step id sits on a background anchor so children keep their own ids (an id on the root hid every child's).
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("upgrade-\(String(describing: m.step))"))
        .interactiveDismissDisabled(!m.canCancel)
    }

    @ViewBuilder private var stepView: some View {
            switch m.step {
            case .intro: IntroStep(m: m, close: close)
            case .signIn: SignInStep(m: m, close: close)
            case .secondFactor: SecondStep(m: m, close: close)
            case .prove: ProveStep(m: m, close: close)
            case .preview: PreviewStep(m: m, close: close)
            case .choose: ChooseStep(m: m, close: close)
            case .duplicates: DuplicatesStep(m: m, close: close)
            case .progress: ProgressStep(m: m)
            case .done: DoneStep(m: m, dismiss: { dismiss() })
            case .failed: FailedStep(m: m, close: close)
            }
    }

    private func close() { m.cancel(); app.upgradeResume = false; dismiss() }
}

// MARK: shared bits

/// System toolbar items. `Back` steps back inside the flow; `Cancel` leaves it.
private struct BackItem: ToolbarContent {
    let title: String
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Button(action: action) { Label(title, systemImage: "chevron.left").labelStyle(.titleAndIcon) }
                .accessibilityIdentifier("upgrade-back")
        }
    }
}

private struct CancelItem: ToolbarContent {
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            Button("Cancel", action: action).accessibilityIdentifier("upgrade-back")
        }
    }
}

private struct Title: View {
    let text: String, sub: String?
    @Environment(\.theme) private var t
    init(_ text: String, _ sub: String? = nil) { self.text = text; self.sub = sub }
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text(text).font(.largeTitle.bold()).accessibilityIdentifier("upgrade-title").accessibilityAddTraits(.isHeader)
            if let sub { Text(sub).font(.body).foregroundStyle(t.textSecondary) }
        }
    }
}

private struct Foot<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View { VStack(spacing: Space.md, content: content).padding(.top, Space.md) }
}

/// A selectable row in an inset-grouped list; none is preselected.
private struct ChoiceRow: View {
    let title: String, detail: String, selected: Bool, id: String
    let action: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.md) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.medium))
                    Text(detail).font(.footnote).foregroundStyle(t.textSecondary)
                }
                Spacer()
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? t.accentDeep : t.textTertiary).imageScale(.large)
            }
            .contentShape(Rectangle())
        }
        .foregroundStyle(t.text).buttonStyle(.plain).accessibilityIdentifier(id)
        .accessibilityValue(selected ? "selected" : "not selected")
        .listRowBackground(t.card)
    }
}

private struct ChoiceList<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View {
        // The flow pads its content by 20; the grouped list brings its own inset.
        List { Section(content: content) }
            .listStyle(.insetGrouped).scrollContentBackground(.hidden).padding(.horizontal, -20)
    }
}

// MARK: steps

private struct IntroStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @Environment(\.openURL) private var openURL

    private static let benefits: [(icon: String, title: String, detail: String)] = [
        ("lock", "Still encrypted on this iPhone", "Beebeeb can't read it."),
        ("key", "Your items go up as they are", "Logins, notes, passkeys and codes."),
        ("person.2", "Sharing and Send come with it", "Part of every Beebeeb plan."),
    ]

    private func web(_ s: String) { if let u = URL(string: s) { openURL(u) } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if m.resuming { resumeBody } else { introBody }
        }
        .toolbar { CancelItem(action: close) }
        .navigationBarBackButtonHidden(true)
    }

    /// PI-O17. NEEDS DATA PI-O17: the account email and "N of M items are up" (no source before sign-in); the logo lockup.
    @ViewBuilder private var resumeBody: some View {
        Spacer()
        Title("Finish turning on sync", "Pass stopped while uploading. Your vault is still on this iPhone.")
        Spacer()
        PrimaryButton(title: "Finish turning on sync", id: "upgrade-start") { m.start() }
        Button("Not now", action: close).font(.body.weight(.semibold)).foregroundStyle(t.textSecondary)
            .frame(maxWidth: .infinity, minHeight: 44).padding(.top, Space.sm).accessibilityIdentifier("upgrade-not-now")
    }

    /// PI-O11. NEEDS DATA PI-O11: "Show my master key" (no reveal flow in this sheet).
    @ViewBuilder private var introBody: some View {
        Title("Turn on sync", "Use this vault on all your devices. Sync needs a Beebeeb account.")
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(Self.benefits.enumerated()), id: \.offset) { i, b in
                HStack(spacing: Space.md) {
                    Image(systemName: b.icon).font(.body).foregroundStyle(t.textSecondary)
                        .rotationEffect(.degrees(b.icon == "key" ? -135 : 0)).frame(width: 28)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(b.title).font(.body)
                        Text(b.detail).font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, Space.md).padding(.horizontal, Space.lg)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("upgrade-benefit-\(i + 1)")
                if i < Self.benefits.count - 1 { Divider().padding(.leading, 56) }
            }
        }
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .padding(.top, Space.lg)
        Text("Before you start, have your master key at hand.").font(.body).foregroundStyle(t.textSecondary)
            .padding(.top, Space.lg).accessibilityIdentifier("upgrade-masterkey-note")
        Spacer()
        Foot {
            PrimaryButton(title: "Sign in", id: "upgrade-start") { m.start() }
            GlassButton(title: "Create a Beebeeb account", id: "upgrade-create") { web("https://app.beebeeb.io") }
                .tint(t.text)
            HStack(spacing: 4) {
                Button("Get Beebeeb") { web("https://beebeeb.io") }.underline().accessibilityIdentifier("upgrade-plans")
                Text("· plans on beebeeb.io")
            }.font(.body).foregroundStyle(t.textSecondary)
        }
    }
}

private struct SignInStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var email = ""
    @State private var password = ""
    @State private var reveal = false

    private func submit() {
        guard !email.isEmpty, !password.isEmpty, !m.busy else { return }
        Task { await m.signIn(email: email.trimmingCharacters(in: .whitespaces), password: password) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Title("Sign in to Pass", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
            Spacer().frame(height: Space.lg)
            VStack(alignment: .leading, spacing: Space.lg) {
                BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                    .keyboardType(.emailAddress).textContentType(.username)
                BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
                    Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
                }.textContentType(.password)
                ErrorLine(text: m.error)
            }
            Spacer()
            PrimaryButton(title: "Sign in", busy: m.busy, id: "sign-in", action: submit).disabled(email.isEmpty || password.isEmpty)
        }
        .toolbar { BackItem(title: "Back") { m.error = nil; m.step = .intro } }
        .navigationBarBackButtonHidden(true)
    }
}

private struct SecondStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var code = ""
    @State private var backup = false
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Title(backup ? "Use a backup code" : "Two-factor authentication",
                  backup ? "Enter one of the backup codes you saved when you turned on two-factor."
                         : "Your account is protected with two-factor. Enter the 6-digit code from your authenticator app.")
            Spacer().frame(height: Space.lg)
            if backup {
                BBField(label: "Backup code", icon: "key", text: $code, id: "code", onSubmit: { Task { await m.verifySecondFactor(code) } }) { EmptyView() }
            } else {
                ZStack {
                    HStack(spacing: 10) {
                        ForEach(0..<6, id: \.self) { i in
                            let chars = Array(code)
                            ZStack {
                                RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                                RoundedRectangle(cornerRadius: Radius.xl)
                                    .stroke(m.error != nil ? t.red : (i == chars.count && focused ? t.accent : t.cardBorder),
                                            lineWidth: m.error != nil || (i == chars.count && focused) ? 2 : 0.5)
                                if i < chars.count { Text(String(chars[i])).font(.system(.title2, design: .monospaced).weight(.medium)) }
                            }.frame(height: 52)
                        }
                    }
                    TextField("", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                        .focused($focused).opacity(0.02).accessibilityIdentifier("code")
                }.contentShape(Rectangle()).onTapGesture { focused = true }
            }
            Button(backup ? "Use the 6-digit code" : "Use a backup code") { code = ""; backup.toggle(); m.error = nil }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).padding(.top, Space.lg)
                .accessibilityIdentifier("toggle-backup")
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            PrimaryButton(title: "Verify", busy: m.busy, id: "verify") { Task { await m.verifySecondFactor(code) } }
                .disabled(backup ? code.isEmpty : code.count < 6)
                .onChange(of: code) { _, v in
                    guard !backup else { return }
                    let d = String(v.filter(\.isNumber).prefix(6))
                    if d != v { code = d }
                    if d.count == 6, !m.busy { Task { await m.verifySecondFactor(d) } }
                }
                .onAppear { focused = true }
        }
        .toolbar { BackItem(title: "Sign in") { m.error = nil; m.step = .signIn } }
        .navigationBarBackButtonHidden(true)
    }
}

/// Not drawn (nearest PI-A23/A24): this vault's phrase, or the account's typed.
private struct ProveStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var typing = false
    @State private var words = Array(repeating: "", count: 12)
    @FocusState private var focus: Int?

    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }

    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; focus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        focus = min(i + parts.count, 11)
    }

    private func box(_ i: Int) -> some View {
        HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 16, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.bbMono).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .focused($focus, equals: i).onSubmit { if i < 11 { focus = i + 1 } }
                .accessibilityIdentifier(i == 0 ? "phrase" : "word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(height: 44)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(m.wrongPhrase ? t.red : (focus == i ? t.accent : t.cardBorder),
                                                                  lineWidth: m.wrongPhrase || focus == i ? 2 : 0.5))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 1, total: 3, name: "Master key").padding(.top, Space.md).padding(.bottom, Space.lg)
            Title("Prove it is your account", typing
                  ? "Type the 12-word recovery phrase of your Beebeeb account. Beebeeb never sees it."
                  : "Is this vault's recovery phrase the same as your account's? If you created the account with \"I already have a recovery phrase\", it is.")
            Spacer().frame(height: Space.lg)
            if typing {
                VStack(spacing: 8) {
                    ForEach(0..<4, id: \.self) { r in HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } } }
                }
            }
            if m.wrongPhrase {
                Label("That phrase doesn't belong to this account. Check each word and try again.", systemImage: "exclamationmark.circle")
                    .font(.subheadline).foregroundStyle(t.redText).padding(.top, Space.md).accessibilityIdentifier("upgrade-wrong-phrase")
            }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            Foot {
                if typing {
                    PrimaryButton(title: "Continue", busy: m.busy, id: "upgrade-prove-typed") { Task { await m.prove(phrase: phrase) } }.disabled(!complete)
                } else {
                    PrimaryButton(title: "Use this vault's recovery phrase", busy: m.busy, id: "upgrade-prove-own") { Task { await m.prove(phrase: nil) } }
                    GlassButton(title: "Type the account's phrase", id: "upgrade-prove-type") { m.wrongPhrase = false; m.error = nil; typing = true }
                }
            }
        }
        .toolbar { BackItem(title: "Back") { m.error = nil; m.wrongPhrase = false; if typing { typing = false } else { m.step = .signIn } } }
        .navigationBarBackButtonHidden(true)
    }
}

private func countLine(_ n: Int, _ one: String, _ many: String) -> String { "\(n) \(n == 1 ? one : many)" }

/// Not drawn (nearest PI-A58): what will be copied, counted by the core.
private struct PreviewStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    private func sum(_ f: (PlanVaultFfi) -> UInt64) -> Int { Int(m.plan?.vaults.reduce(0) { $0 + f($1) } ?? 0) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            let vaults = m.plan?.vaults ?? []
            let dropped = sum { $0.historyDropped }
            StepProgress(step: 2, total: 3, name: "Check").padding(.top, Space.md).padding(.bottom, Space.lg)
            Title("Ready to copy", "This is what moves to your account. Nothing is deleted from this iPhone until every item is checked.")
            Spacer().frame(height: Space.lg)
            VStack(alignment: .leading, spacing: 0) {
                Text("WHAT GETS COPIED").font(.caption).tracking(0.6).foregroundStyle(t.textTertiary).padding(.leading, 16).padding(.bottom, 6)
                VStack(spacing: 0) {
                    row("Vaults", "\(vaults.count)", id: "upgrade-count-vaults")
                    Divider()
                    row("Items", "\(sum { $0.items })", id: "upgrade-count-items")
                    Divider()
                    row("One-time codes", "\(sum { $0.totp })", id: "upgrade-count-totp")
                    Divider()
                    row("Passkeys", "\(sum { $0.passkeys })", id: "upgrade-count-passkeys")
                    Divider()
                    row("Attachments", "\(sum { $0.attachments })", id: "upgrade-count-attachments")
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                Text(dropped > 0 ? "Past versions of \(countLine(dropped, "item", "items")) stay on this iPhone; the account keeps the current version."
                                 : "Past versions stay on this iPhone; the account keeps the current version of each item.")
                    .font(.footnote).foregroundStyle(t.textTertiary).padding(.horizontal, 16).padding(.top, 8)
                    .accessibilityIdentifier("upgrade-history-note")
            }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            PrimaryButton(title: "Continue", id: "upgrade-preview-continue") { m.afterPreview() }
        }
        .toolbar { BackItem(title: "Back") { m.step = .prove } }
        .navigationBarBackButtonHidden(true)
    }

    private func row(_ label: String, _ value: String, id: String) -> some View {
        HStack { Text(label).font(.body); Spacer(); Text(value).font(.system(.body, design: .monospaced)).foregroundStyle(t.textSecondary).accessibilityIdentifier(id) }
            .padding(.horizontal, 16).frame(minHeight: 48)
    }
}

/// Not drawn: Keep as a separate vault, or Merge into <vault>. Neither is preselected.
private struct ChooseStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 3, total: 3, name: "Where").padding(.top, Space.md).padding(.bottom, Space.lg)
            Title("This account already has vaults", "Choose where this vault goes. You can't change it once the copy starts.")
            Spacer().frame(height: Space.lg)
            ChoiceList {
                ChoiceRow(title: "Keep as a separate vault", detail: "Added next to your account's vaults, nothing mixed.",
                          selected: m.choice == .separate, id: "upgrade-choice-separate") { m.choice = .separate }
                ForEach(m.plan?.accountVaults ?? [], id: \.id) { v in
                    ChoiceRow(title: "Merge into \(v.name)", detail: "Items join this vault; matching items are handled next.",
                              selected: m.choice == .merge(v.id), id: "upgrade-choice-merge-\(v.name)") { m.choice = .merge(v.id) }
                }
            }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer(minLength: 0)
            PrimaryButton(title: "Continue", busy: m.busy, id: "upgrade-choice-continue") { Task { await m.afterChoice() } }.disabled(m.choice == nil)
        }
        .toolbar { BackItem(title: "Back") { m.choice = nil; m.step = .preview } }
        .navigationBarBackButtonHidden(true)
    }
}

/// Not drawn: items that exist on both sides. Keep both, or keep the newer one. Neither is preselected.
private struct DuplicatesStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            let dups = m.plan?.duplicates ?? []
            StepProgress(step: 3, total: 3, name: "Where").padding(.top, Space.md).padding(.bottom, Space.lg)
            Title(countLine(dups.count, "item is", "items are") + " in both places", "Matching titles: " + dups.prefix(3).map(\.title).joined(separator: ", ") + (dups.count > 3 ? " and more." : "."))
            Spacer().frame(height: Space.sm)
            ChoiceList {
                ChoiceRow(title: "Keep both", detail: "Both copies end up in the vault.", selected: m.rule == .keepBoth, id: "upgrade-rule-both") { m.rule = .keepBoth }
                ChoiceRow(title: "Keep the newer one", detail: "The most recently changed copy wins; the older is not copied.", selected: m.rule == .keepNewer, id: "upgrade-rule-newer") { m.rule = .keepNewer }
            }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            PrimaryButton(title: "Copy to account", busy: m.busy, id: "upgrade-dup-continue") { Task { await m.run() } }.disabled(m.rule == nil)
        }
        .toolbar { BackItem(title: "Back") { m.rule = nil; m.step = .choose } }
        .navigationBarBackButtonHidden(true)
    }
}

/// Not drawn (nearest PI-A43).
private struct ProgressStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 64)
            Title("Copying your vault", "Keep the app open. Each item is checked after it is copied.")
            Spacer().frame(height: Space.xl)
            if m.total > 0 { ProgressView(value: Double(m.done), total: Double(m.total)).tint(t.accent).accessibilityIdentifier("upgrade-progress") }
            else { ProgressView().tint(t.accent) }
            Text(m.total > 0 ? "\(m.done) of \(m.total)" : "Starting").font(.system(.footnote, design: .monospaced)).foregroundStyle(t.textTertiary).padding(.top, Space.sm)
            Spacer()
        }
        .navigationBarBackButtonHidden(true)
    }
}

/// Not drawn (nearest PI-A44).
private struct DoneStep: View {
    @ObservedObject var m: UpgradeModel
    let dismiss: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 64)
            Image(systemName: "checkmark.circle.fill").font(.largeTitle).imageScale(.large).foregroundStyle(t.green)
            Spacer().frame(height: Space.lg)
            Title("Sync is on", "Your vault is in your account and checked: \(m.report?.itemsOk ?? 0) of \(m.report?.itemsTotal ?? 0) items. The copy on this iPhone is gone; your account keeps the vault.")
            Spacer()
            PrimaryButton(title: "Open Pass", id: "upgrade-open") { Task { await m.openVault(); dismiss() } }
        }
        .navigationBarBackButtonHidden(true)
    }
}

private struct FailedStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 64)
            Image(systemName: "exclamationmark.triangle").font(.largeTitle).foregroundStyle(t.redText)
            Spacer().frame(height: Space.lg)
            Title("That didn't finish", "Nothing on this iPhone was removed. Try again: the copy carries on where it stopped.")
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            Foot {
                PrimaryButton(title: "Try again", busy: m.busy, id: "upgrade-retry") { Task { await m.retry() } }
                GlassButton(title: "Not now", id: "upgrade-failed-close", action: close)
            }
        }
        .navigationBarBackButtonHidden(true)
    }
}
