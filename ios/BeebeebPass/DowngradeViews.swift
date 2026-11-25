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
        VStack(alignment: .leading, spacing: 0) {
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
        .padding(.horizontal, 20).padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(t.surface.ignoresSafeArea())
        .interactiveDismissDisabled(model.step != .plan)
        .task { await model.loadPlan() }
    }
}

private struct Title: View {
    @Environment(\.theme) private var t
    let title: String, sub: String
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 28, weight: .bold)).tracking(-0.5)
            Text(sub).font(.system(size: 17)).foregroundStyle(t.textSecondary)
        }.padding(.top, Space.lg)
    }
}

private struct Bar: View {
    @Environment(\.theme) private var t
    let lit: Int
    var body: some View {
        HStack(spacing: 6) {
            ForEach(1...4, id: \.self) { Capsule().fill($0 <= lit ? t.text : t.cardBorder).frame(height: 2) }
            Text("\(lit) of 4").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize().padding(.leading, 6)
        }.padding(.top, Space.xl)
    }
}

private func countLabel(_ n: UInt64, _ one: String, _ many: String) -> String { n == 1 ? "1 \(one)" : "\(n) \(many)" }

// MARK: 1 plan

private struct DowngradePlanView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    let cancel: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Bar(lit: 1)
            Title(title: "Go offline", sub: "A copy of your vaults is kept on this iPhone, locked with a new password. Then you are signed out of your account here.")
            if let p = model.plan {
                VStack(spacing: 0) {
                    ForEach(Array(p.vaults.enumerated()), id: \.element.id) { i, v in
                        if i > 0 { Divider().overlay(t.separator) }
                        HStack {
                            Image(systemName: "lock").frame(width: 22).foregroundStyle(t.textSecondary)
                            Text(v.name).font(.system(size: 17))
                            Spacer()
                            Text(countLabel(v.items, "item", "items")).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                        }.padding(.horizontal, 14).frame(height: 46).accessibilityElement(children: .combine)
                    }
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                .accessibilityIdentifier("downgrade-plan-vaults")
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "person.2").foregroundStyle(t.textSecondary).frame(width: 22)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Vaults shared with you are not copied").font(.system(size: 15, weight: .semibold))
                        if !model.sharedSkipped.isEmpty {
                            Text(model.sharedSkipped.map(\.name).joined(separator: ", ")).font(.system(size: 14)).foregroundStyle(t.textSecondary)
                        }
                    }
                }.accessibilityIdentifier("downgrade-shared-note")
            } else if model.busy { ProgressView().frame(maxWidth: .infinity).padding(.top, 30) }
            ErrorLine(text: model.error)
            Spacer()
            PrimaryButton(title: "Continue", busy: false, id: "downgrade-continue") { model.error = nil; model.step = .password }
                .disabled(model.plan == nil).opacity(model.plan == nil ? 0.5 : 1)
            Button("Cancel", action: cancel).font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary)
                .frame(maxWidth: .infinity).accessibilityIdentifier("downgrade-cancel")
        }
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
                Button(action: back) { Label("Back", systemImage: "chevron.left").font(.system(size: 17)) }
                    .foregroundStyle(t.text).padding(.top, Space.md).accessibilityIdentifier("downgrade-back")
                Bar(lit: 2).padding(.top, 0)
                Title(title: "Choose a password for this iPhone", sub: "It only unlocks the offline copy on this iPhone. Your account password stays as it is.")
                field("New password", $pw, "downgrade-password")
                if !pw.isEmpty {
                    Text(pw.count < Int(c.minLength) ? "Needs at least \(c.minLength) characters." : ["", "Weak.", "Okay.", "Good.", "Strong."][min(4, max(1, Int(c.score)))])
                        .font(.system(size: 14)).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-strength")
                }
                field("Confirm password", $again, "downgrade-password-again")
                if !again.isEmpty && pw != again {
                    Text("The two passwords don't match.").font(.system(size: 14)).foregroundStyle(t.redText)
                }
                Text("Beebeeb can't reset it: there is no account behind this copy. If you forget it, only the new 12-word master key opens it.")
                    .font(.system(size: 15)).foregroundStyle(t.textTertiary)
                ErrorLine(text: model.error)
                PrimaryButton(title: "Copy my vaults", busy: false, id: "downgrade-copy") { let p = pw; Task { await model.run(password: p, app: app) } }
                    .disabled(!valid).opacity(valid ? 1 : 0.5)
            }
        }.scrollDismissesKeyboard(.interactively)
    }
    private func field(_ label: String, _ text: Binding<String>, _ id: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 10) {
                Image(systemName: "lock").foregroundStyle(t.textTertiary).frame(width: 18)
                Group { if reveal { TextField("", text: text) } else { SecureField("", text: text) } }
                    .textInputAutocapitalization(.never).autocorrectionDisabled().accessibilityIdentifier(id)
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
                    .accessibilityIdentifier("\(id)-reveal")
            }
            .font(.system(size: 17)).padding(.horizontal, 14).frame(height: 46)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

// MARK: 3 progress

private struct DowngradeRunningView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Bar(lit: 3)
            Title(title: "Copying your vaults", sub: "Keep Beebeeb open. Nothing leaves your account until every item is checked.")
            ProgressView(value: Double(min(model.done, max(model.total, 1))), total: Double(max(model.total, 1)))
                .tint(t.accent).padding(.top, Space.md).accessibilityIdentifier("downgrade-progress")
            Text("\(model.done) of \(model.total) items").font(.system(size: 15, design: .monospaced)).foregroundStyle(t.textSecondary)
                .accessibilityIdentifier("downgrade-progress-label")
            Spacer()
        }
    }
}

// MARK: 4 verified report

private struct DowngradeReportView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Bar(lit: 3)
            HStack(spacing: 10) {
                Image(systemName: "checkmark.circle.fill").font(.system(size: 28)).foregroundStyle(t.green)
                Text("Copied and checked").font(.system(size: 28, weight: .bold)).tracking(-0.5)
            }.padding(.top, Space.lg)
            if let r = model.report {
                VStack(alignment: .leading, spacing: 6) {
                    Text("\(r.itemsOk) of \(r.itemsTotal) items").font(.system(size: 17, weight: .semibold)).accessibilityIdentifier("downgrade-report-items")
                    if r.attachmentsTotal > 0 { Text("\(r.attachmentsOk) of \(r.attachmentsTotal) attachments").font(.system(size: 15)).foregroundStyle(t.textSecondary) }
                    Text("Shared vaults copied: 0").font(.system(size: 15)).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-report-shared")
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }
            Text("The offline copy has a new 12-word master key. Write it down next.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
            Spacer()
            PrimaryButton(title: "Show my new master key", id: "downgrade-report-continue") { model.step = .phrase }
        }
    }
}

// MARK: 5 new phrase (PI-A39 layout)

private struct DowngradePhraseView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    @State private var saved = false
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Bar(lit: 4)
            Title(title: "Your new master key", sub: "This is the key to the offline copy on this iPhone. It replaces nothing in your account.")
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                ForEach(Array(model.words.enumerated()), id: \.offset) { i, w in
                    HStack(spacing: 6) {
                        Text("\(i + 1)").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 18, alignment: .trailing)
                        Text(w).font(.system(size: 15, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
                        Spacer(minLength: 0)
                    }.padding(.horizontal, 8).frame(height: 38)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                }
            }.accessibilityIdentifier("downgrade-words")
            Label("Write these 12 words on paper. Anyone with them can open your offline copy. If you lose them and forget your password, nobody can recover it.",
                  systemImage: "exclamationmark.circle")
                .font(.system(size: 14)).foregroundStyle(t.redText).padding(12)
                .background(t.red.opacity(0.12), in: RoundedRectangle(cornerRadius: Radius.xl))
            Button { saved.toggle() } label: {
                HStack(spacing: 10) {
                    Image(systemName: saved ? "checkmark.square.fill" : "square").foregroundStyle(saved ? t.accentDeep : t.textTertiary)
                    Text("I have written them down").font(.system(size: 15))
                }
            }.buttonStyle(.plain).accessibilityIdentifier("downgrade-phrase-saved")
            Spacer()
            ErrorLine(text: model.error)
            PrimaryButton(title: "Continue", id: "downgrade-phrase-continue") {
                if model.continueFromPhrase() { model.step = .faceId }
            }.disabled(!saved).opacity(saved ? 1 : 0.5)
        }
    }
}

// MARK: 6 Face ID offer (PI-01d)

private struct DowngradeFaceIdView: View {
    @Environment(\.theme) private var t
    @ObservedObject var model: DowngradeModel
    let go: (Bool) -> Void
    var body: some View {
        let ok = KeyStore.biometryAvailable
        VStack(spacing: Space.lg) {
            ZStack {
                Circle().stroke(t.separatorStrong, lineWidth: 3)
                if ok { Circle().trim(from: 0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-30)) }
                Image(systemName: "faceid").font(.system(size: 52, weight: .light)).foregroundStyle(ok ? t.text : t.textTertiary)
            }.frame(width: 112, height: 112).padding(.top, 60)
            Text(ok ? "Turn on Face ID" : "Face ID isn't available").font(.system(size: 30, weight: .bold))
            Text(ok ? "Unlock the offline copy with a glance instead of typing your password. Face ID only unlocks Pass on this iPhone; your face data stays with iOS."
                 : "Face ID isn't set up on this iPhone, or Pass isn't allowed to use it. Unlock with your new password. You can turn Face ID on later in Settings.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Spacer()
            if model.finishing {
                ProgressView().frame(height: 50)
            } else if ok {
                PrimaryButton(title: "Turn on Face ID", id: "downgrade-faceid-enable") { go(true) }
                Button("Not now, I'll use my password") { go(false) }
                    .font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary).accessibilityIdentifier("downgrade-faceid-skip")
            } else {
                PrimaryButton(title: "Continue with password", id: "downgrade-faceid-skip") { go(false) }
            }
        }
    }
}
