import SwiftUI

/// po-i7: "Go offline" (Settings) and "Keep a copy on this iPhone" (sign-out sheet). Full-screen cover.
/// Nearest frames: PI-A58 plan, PI-A36 password, PI-A43 progress, PI-A44 report, PI-A39 phrase, PI-01d Face ID.
struct DowngradeFlow: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @StateObject private var model: DowngradeModel

    init(session: PassSession) { _model = StateObject(wrappedValue: DowngradeModel(session: session)) }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) { stepView }
                .padding(.horizontal, 20).padding(.bottom, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(t.surface.ignoresSafeArea())
                .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled(model.step != .plan)
        .task { await model.loadPlan() }
    }

    @ViewBuilder private var stepView: some View {
            switch model.step {
            case .plan: DowngradePlanView(model: model) { dismiss() }
            case .password: DowngradePasswordView(model: model) { model.step = .plan }
            case .running: DowngradeRunningView(model: model)
            case .report: DowngradeReportView(model: model)
            case .phrase: DowngradePhraseView(model: model)
            case .faceId: DowngradeFaceIdView(model: model) { start in
                model.wantFaceId = start
                let m = model, a = app
                Task { await m.finish(a); dismiss() }
            }
            }
    }
}

private struct Title: View {
    @Environment(\.theme) private var t
    let title: LocalizedStringResource, sub: LocalizedStringResource
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
            Text(sub).font(.body).foregroundStyle(t.textSecondary)
        }
    }
}

/// System toolbar items: Back inside the flow, Cancel on the first step.
private struct BackItem: ToolbarContent {
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Button(action: action) { Label("Back", systemImage: "chevron.left").labelStyle(.titleAndIcon) }
                .accessibilityIdentifier("downgrade-back")
        }
    }
}

/// A step that fills the screen as drawn while it fits, and scrolls when the text size makes it taller than the
/// screen: nothing is cut and the button at the end stays reachable.
struct FitOrScroll<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        ViewThatFits(in: .vertical) {
            content()
            ScrollView { content() }.scrollBounceBehavior(.basedOnSize)
        }
    }
}

/// The reveal button of a password field: an icon only, so it carries its own label.
private func revealLabel(_ shown: Bool) -> Text { shown ? Text("Hide password") : Text("Show password") }

// MARK: 1 plan

private struct DowngradePlanView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    let cancel: () -> Void
    var body: some View {
        FitOrScroll { VStack(alignment: .leading, spacing: Space.lg) {
            StepProgress(step: 1, total: 4, name: String(localized: "Plan", comment: "Go offline, name of step 1"))
            Title(title: "Go offline", sub: "A copy of your vaults is kept on this iPhone, locked with a new password. Then you are signed out of your account here. To sign in again on this iPhone you need your password and either your 12 words or another signed-in device.")
            if let p = model.plan {
                if p.vaults.isEmpty {
                    Text("You have no vault of your own to copy.").font(.body).foregroundStyle(t.textSecondary)
                        .accessibilityIdentifier("downgrade-plan-empty")
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(p.vaults.enumerated()), id: \.element.id) { i, v in
                            if i > 0 { Divider().overlay(t.separator) }
                            HStack {
                                Image(systemName: "lock").frame(width: 22).foregroundStyle(t.textSecondary).accessibilityHidden(true)
                                Text(verbatim: v.name).font(.body)
                                Spacer()
                                Text("^[\(Int(v.items)) item](inflect: true)").font(.subheadline).foregroundStyle(t.textSecondary)
                            }.padding(.horizontal, 14).frame(minHeight: 46).accessibilityElement(children: .combine)
                        }
                    }
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    .accessibilityIdentifier("downgrade-plan-vaults")
                }
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "person.2").foregroundStyle(t.textSecondary).frame(width: 22).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Vaults shared with you are not copied").font(.subheadline.weight(.semibold))
                        if !model.sharedSkipped.isEmpty {
                            Text(verbatim: model.sharedSkipped.map(\.name).formatted(.list(type: .and, width: .narrow)))
                                .font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                    }
                }.accessibilityElement(children: .combine).accessibilityIdentifier("downgrade-shared-note")
            } else if model.busy { ProgressView().frame(maxWidth: .infinity).padding(.top, 30) }
            ErrorLine(text: model.error)
            Spacer()
            PrimaryButton(title: String(localized: "Continue"), busy: false, id: "downgrade-continue") { model.error = nil; model.step = .password }
                .disabled(model.plan?.vaults.isEmpty ?? true)
        }
        .padding(.top, Space.md) }
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel).accessibilityIdentifier("downgrade-cancel") } }
        .navigationBarBackButtonHidden(true)
    }
}

// MARK: 2 password

private struct DowngradePasswordView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    let back: () -> Void
    @State private var pw = ""
    @State private var again = ""
    @State private var reveal = false
    private var check: PasswordCheckFfi { localPasswordCheck(password: pw) }
    private var valid: Bool { check.ok && pw == again }
    var body: some View {
        let c = check
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                StepProgress(step: 2, total: 4, name: String(localized: "Password", comment: "Go offline, name of step 2"))
                Title(title: "Choose a password for this iPhone", sub: "It only unlocks the offline copy on this iPhone. Your account password stays as it is.")
                field(String(localized: "New password"), $pw, "downgrade-password")
                if !pw.isEmpty {
                    Text(verbatim: strength(c))
                        .font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-strength")
                }
                field(String(localized: "Confirm password"), $again, "downgrade-password-again")
                if !again.isEmpty && pw != again {
                    Text("The two passwords don't match.").font(.subheadline).foregroundStyle(t.redText)
                }
                Text("Beebeeb can't reset it: there is no account behind this copy. If you forget it, only the new 12-word master key opens it.")
                    .font(.subheadline).foregroundStyle(t.textTertiary)
                ErrorLine(text: model.error)
                PrimaryButton(title: String(localized: "Copy my vaults"), busy: false, id: "downgrade-copy") { let p = pw; Task { await model.run(password: p, app: app) } }
                    .disabled(!valid).padding(.top, Space.md)
            }
            .padding(.top, Space.md)
        }.scrollDismissesKeyboard(.interactively)
        .toolbar { BackItem(action: back) }
        .navigationBarBackButtonHidden(true)
    }
    /// The line under the new password: too short, or how strong the core rates it.
    private func strength(_ c: PasswordCheckFfi) -> String {
        if pw.count < Int(c.minLength) { return String(localized: "Needs at least \(Int(c.minLength)) characters.") }
        switch min(4, max(1, Int(c.score))) {
        case 1: return String(localized: "Weak.", comment: "Password strength")
        case 2: return String(localized: "Okay.", comment: "Password strength")
        case 3: return String(localized: "Good.", comment: "Password strength")
        default: return String(localized: "Strong.", comment: "Password strength")
        }
    }
    /// `label` is already localised by the caller.
    private func field(_ label: String, _ text: Binding<String>, _ id: String) -> some View {
        BBField(label: label, icon: "lock", text: text, secure: true, reveal: reveal, id: id) {
            // The eye is drawn small; its tap area is 44 pt, laid out so the field keeps its height.
            Button { reveal.toggle() } label: {
                Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }.buttonStyle(.plain).padding(.vertical, -12).padding(.horizontal, -9)
                .accessibilityLabel(revealLabel(reveal)).accessibilityIdentifier("\(id)-reveal")
        }
    }
}

// MARK: 3 progress

private struct DowngradeRunningView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    var body: some View {
        FitOrScroll { VStack(alignment: .leading, spacing: Space.lg) {
            Spacer(minLength: 64)
            Title(title: "Copying your vaults", sub: "Keep Beebeeb open. Nothing leaves your account until every item is checked.")
            ProgressView(value: Double(min(model.done, max(model.total, 1))), total: Double(max(model.total, 1)))
                .tint(t.accent).padding(.top, Space.md).accessibilityLabel("Copying your vaults").accessibilityIdentifier("downgrade-progress")
            Text("\(Int(model.done)) of ^[\(Int(model.total)) item](inflect: true)", comment: "Go offline progress: items copied so far of all items")
                .font(.system(.subheadline, design: .monospaced)).foregroundStyle(t.textSecondary)
                .accessibilityIdentifier("downgrade-progress-label")
            Spacer()
        } }
    }
}

// MARK: 4 verified report

private struct DowngradeReportView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    var body: some View {
        FitOrScroll { VStack(alignment: .leading, spacing: Space.lg) {
            Spacer(minLength: 32)
            HStack(spacing: 10) {
                Image(systemName: "checkmark.circle.fill").font(.title).foregroundStyle(t.green).accessibilityHidden(true)
                Text("Copied and checked").font(.title.bold()).accessibilityAddTraits(.isHeader)
            }
            if let r = model.report {
                VStack(alignment: .leading, spacing: 6) {
                    Text("\(Int(r.itemsOk)) of ^[\(Int(r.itemsTotal)) item](inflect: true)", comment: "Go offline report: items copied and checked, of all items")
                        .font(.body.weight(.semibold)).accessibilityIdentifier("downgrade-report-items")
                    if r.attachmentsTotal > 0 {
                        Text("\(Int(r.attachmentsOk)) of ^[\(Int(r.attachmentsTotal)) attachment](inflect: true)", comment: "Go offline report: attachments copied, of all attachments")
                            .font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Text("Shared vaults copied: 0").font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-report-shared")
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }
            if !model.missing.isEmpty {
                Text(verbatim: MissingFiles.copyText(model.missing)).font(.body).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("downgrade-report-missing")
            }
            if let locked = model.lockedInCopy {
                Text(verbatim: locked)
                    .font(.body).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-report-locked")
            }
            Text("The offline copy has a new 12-word master key. Write it down next.").font(.body).foregroundStyle(t.textSecondary)
            Spacer()
            PrimaryButton(title: String(localized: "Show my new master key"), id: "downgrade-report-continue") { model.step = .phrase }
        } }
    }
}

// MARK: 5 new phrase (PI-A39 layout)

private struct DowngradePhraseView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    @State private var saved = false
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        FitOrScroll { VStack(alignment: .leading, spacing: Space.md) {
            StepProgress(step: 4, total: 4, name: String(localized: "Master key", comment: "Go offline, name of step 4")).padding(.top, Space.md)
            Title(title: "Your new master key", sub: "This is the key to the offline copy on this iPhone. It replaces nothing in your account.")
            // One column at the accessibility sizes: three would cut the words.
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: typeSize.isAccessibilitySize ? 1 : 3), spacing: 8) {
                ForEach(Array(model.words.enumerated()), id: \.offset) { i, w in
                    HStack(spacing: 6) {
                        Text(verbatim: "\(i + 1)").font(.system(.caption, design: .monospaced)).foregroundStyle(t.textQuaternary)
                            .frame(minWidth: 18, alignment: .trailing)
                        Text(verbatim: w).font(.system(.subheadline, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
                        Spacer(minLength: 0)
                    }.padding(.horizontal, 8).frame(minHeight: 38)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text("Word \(i + 1): \(w)", comment: "One of the 12 master key words, read by VoiceOver"))
                }
            }.accessibilityIdentifier("downgrade-words")
            Label("Write these 12 words on paper. Anyone with them can open your offline copy. If you lose them and forget your password, nobody can recover it.",
                  systemImage: "exclamationmark.circle")
                .font(.subheadline).foregroundStyle(t.redText).padding(12)
                .background(t.red.opacity(0.12), in: RoundedRectangle(cornerRadius: Radius.xl))
            Button { saved.toggle() } label: {
                HStack(spacing: 10) {
                    Image(systemName: saved ? "checkmark.square.fill" : "square").foregroundStyle(saved ? t.accentDeep : t.textTertiary)
                        .accessibilityHidden(true)
                    Text("I have written them down").font(.subheadline)
                // 44 pt to tap; the negative padding keeps the box where the step draws it.
                }.frame(minHeight: 44).contentShape(Rectangle()).padding(.vertical, -12)
            // A tick box: with the toggle trait VoiceOver reads the value 1/0 as on/off.
            }.buttonStyle(.plain).accessibilityAddTraits(.isToggle).accessibilityValue(Text(verbatim: saved ? "1" : "0"))
                .accessibilityIdentifier("downgrade-phrase-saved")
            Spacer()
            ErrorLine(text: model.error)
            PrimaryButton(title: String(localized: "Continue"), id: "downgrade-phrase-continue") {
                if model.continueFromPhrase() { model.step = .faceId }
            }.disabled(!saved)
        } }
    }
}

// MARK: 6 Face ID offer (PI-01d)

private struct DowngradeFaceIdView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    let go: (Bool) -> Void
    var body: some View {
        let ok = KeyStore.biometryAvailable
        FitOrScroll { VStack(spacing: Space.lg) {
            ZStack {
                Circle().stroke(t.separatorStrong, lineWidth: 3)
                if ok { Circle().trim(from: 0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-30)) }
                Image(systemName: "faceid").font(.system(.largeTitle).weight(.light)).imageScale(.large).foregroundStyle(ok ? t.text : t.textTertiary)
            }.frame(width: 112, height: 112).padding(.top, 60).accessibilityHidden(true)
            (ok ? Text("Turn on Face ID") : Text("Face ID isn't available")).font(.title.bold()).accessibilityAddTraits(.isHeader)
            (ok ? Text("Unlock the offline copy with a glance instead of typing your password. Face ID only unlocks Pass on this iPhone; your face data stays with iOS.")
                 : Text("Face ID isn't set up on this iPhone, or Pass isn't allowed to use it. Unlock with your new password. You can turn Face ID on later in Settings."))
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Spacer()
            if model.finishing {
                ProgressView().frame(height: 50)
            } else if ok {
                PrimaryButton(title: String(localized: "Turn on Face ID"), id: "downgrade-faceid-enable") { go(true) }
                GlassButton(title: String(localized: "Not now, I'll use my password"), id: "downgrade-faceid-skip") { go(false) }
            } else {
                PrimaryButton(title: String(localized: "Continue with password"), id: "downgrade-faceid-skip") { go(false) }
            }
        } }
    }
}
