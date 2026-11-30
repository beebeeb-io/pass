import SwiftUI
import UIKit

/// PI-A07..A10: sign in with another device (requesting side). The view follows `app.link`:
/// waiting (QR, code, countdown), approved, denied, expired.
struct DeviceLinkView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t

    var body: some View {
        if let l = app.link {
            Group {
                switch l.phase {
                case .approved: approved
                case .denied: denied
                default: code(l)
                }
            }
            .onAppear { UIApplication.shared.isIdleTimerDisabled = true }
            .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
        }
    }

    private var back: some View {
        Button { Task { await app.leaveLink() } } label: {
            Label("Sign in", systemImage: "chevron.left").font(.body)
        }.foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("link-back")
    }

    private var instead: some View {
        Button { Task { await app.leaveLink() } } label: {
            Text("Use email and password instead").font(.body.weight(.medium))
                .foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).frame(height: 44)
        }.accessibilityIdentifier("link-instead")
    }

    private func code(_ l: LinkInfo) -> some View {
        let expired = l.phase == .expired
        return VStack(alignment: .leading, spacing: Space.lg) {
            back
            VStack(alignment: .leading, spacing: Space.sm) {
                Text("Sign in with another device").font(.largeTitle.bold())
                    .fixedSize(horizontal: false, vertical: true)
                Text("On a phone or Mac where you're signed in to any Beebeeb app, open Account, then Approve a sign-in. Scan this code, then type the code below.")
                    .font(.subheadline).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if expired {
                LinkBanner(tone: .red, icon: "exclamationmark.circle", title: "This code expired", text: "Nothing was signed in. Ask for a new code.")
            }
            VStack(spacing: Space.sm) {
                QRPathView(path: l.qrPath, size: CGFloat(l.size)).frame(width: 156, height: 156)
                    .padding(12).background(Color.white, in: RoundedRectangle(cornerRadius: 18))
                    .opacity(expired ? 0.35 : 1)
                    .accessibilityLabel("QR code to scan on the approving device")
                Text(l.code).font(.title.weight(.medium).monospaced()).tracking(3)
                    .foregroundStyle(expired ? t.textQuaternary : t.text).accessibilityIdentifier("link-code")
                if expired {
                    LinkPill(text: "Expired", dot: false)
                } else {
                    HStack(spacing: 8) {
                        Countdown(deadline: l.deadline)
                        LinkPill(text: "Waiting for approval", dot: true)
                    }
                }
            }.frame(maxWidth: .infinity)
            HStack {
                Image(systemName: "iphone").frame(width: 18).foregroundStyle(t.textSecondary)
                Text("Asking as").font(.body)
                Spacer()
                Text(UIDevice.current.name).font(.body).foregroundStyle(t.textTertiary)
            }
            .padding(.horizontal, 14).frame(height: 46)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            ErrorLine(text: app.error)
            Spacer(minLength: 0)
            VStack(spacing: 0) {
                if expired {
                    Button { Task { await app.beginLink() } } label: {
                        Label("Get a new code", systemImage: "arrow.clockwise").font(.headline)
                            .frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(t.accentTextOn)
                            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.disabled(app.busy).accessibilityIdentifier("link-new-code")
                }
                instead
            }
        }
        .padding(.horizontal, 20).padding(.bottom, 2)
    }

    // PI-A08: tile 21 pt under the status bar, title, text right under it (the frame's callout size), banner, button low.
    private var approved: some View {
        VStack(spacing: 0) {
            ResultTile(symbol: "checkmark", tint: t.green, fill: t.green.opacity(0.18)).padding(.top, 21)
            Text("Approved").font(.largeTitle.bold()).padding(.top, Space.lg)
            Text("Your other device approved this iPhone. Pass is opening with your account. Nothing was typed, and your password stayed with you.")
                .font(.callout).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
            LinkBanner(tone: .amber, icon: "lock", title: "Keys arrived encrypted for this device only",
                       text: "Beebeeb relayed them without being able to read them.").padding(.top, 12)
            Spacer(minLength: Space.lg)
            PrimaryButton(title: "Open Pass", id: "link-open") { app.openAfterLink() }
        }
        .padding(.horizontal, 20).padding(.bottom, 2)
    }

    // PI-A09: back row, tile, title, text right under it; "Ask again" sits directly on the link, as on PI-A10.
    private var denied: some View {
        VStack(spacing: 0) {
            HStack { back; Spacer() }
            ResultTile(symbol: "xmark", tint: t.textSecondary, fill: t.tile).padding(.top, 10)
            Text("Denied").font(.largeTitle.bold()).padding(.top, Space.lg)
            Text("Your other device said no. Nothing was signed in on this iPhone, and no keys were shared.")
                .font(.callout).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
            Spacer(minLength: Space.lg)
            Button { Task { await app.beginLink() } } label: {
                Label("Ask again", systemImage: "arrow.clockwise").font(.headline)
                    .frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(t.accentTextOn)
                    .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
            }.disabled(app.busy).accessibilityIdentifier("link-ask-again")
            instead
        }
        .padding(.horizontal, 20).padding(.bottom, 2)
    }
}

private struct ResultTile: View {
    let symbol: String, tint: Color, fill: Color
    var body: some View {
        Image(systemName: symbol).font(.largeTitle).foregroundStyle(tint)
            .frame(width: 72, height: 72).background(fill, in: RoundedRectangle(cornerRadius: 20))
    }
}

private struct LinkPill: View {
    @Environment(\.theme) private var t
    let text: String, dot: Bool
    var body: some View {
        HStack(spacing: 5) {
            if dot { Circle().fill(t.textSecondary).frame(width: 6, height: 6) }
            Text(text).font(.caption.weight(.medium))
        }
        .foregroundStyle(t.textSecondary).padding(.horizontal, 8).padding(.vertical, 3)
        .background(t.badge, in: Capsule())
    }
}

struct LinkBanner: View {
    enum Tone { case red, amber }
    @Environment(\.theme) private var t
    let tone: Tone, icon: String, title: String, text: String
    var body: some View {
        let c = tone == .red ? t.red : t.accentDeep
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon).foregroundStyle(c).font(.subheadline).padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.footnote.weight(.semibold))
                Text(text).font(.footnote).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
        // PI-A08's amber banner is filled with the accent yellow; the red one (PI-A10) keeps its own tint.
        .background(tone == .red ? c.opacity(0.14) : t.accent.opacity(0.24), in: RoundedRectangle(cornerRadius: 12))
    }
}

/// Ring and "Expires in m:ss" (the server lifetime is 300 s). Announces nothing per second.
private struct Countdown: View {
    @Environment(\.theme) private var t
    let deadline: Date
    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let left = max(0, deadline.timeIntervalSince(ctx.date))
            let s = Int(left.rounded(.up))
            HStack(spacing: 8) {
                ZStack {
                    Circle().stroke(t.cardBorder, lineWidth: 3)
                    Circle().trim(from: 0, to: left / 300).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                }.frame(width: 26, height: 26)
                Text("Expires in \(s / 60):\(String(format: "%02d", s % 60))")
                    .font(.subheadline).foregroundStyle(t.textSecondary).monospacedDigit()
                    .accessibilityIdentifier("link-countdown")
            }
        }
    }
}

/// Draws the core's QR path (`M x y h<run> v1 h-<run> z` runs) in a `size` x `size` module box.
struct QRPathView: View {
    let path: String
    let size: CGFloat

    static func rects(_ d: String) -> [CGRect] {
        var out: [CGRect] = []
        for part in d.split(separator: "M") {
            // "x yh<run>v1h-<run>z"
            let s = part.split(separator: "h", maxSplits: 1)
            guard s.count == 2 else { continue }
            let xy = s[0].split(separator: " ")
            let run = s[1].prefix { $0.isNumber }
            if xy.count == 2, let x = Double(xy[0]), let y = Double(xy[1]), let r = Double(run) {
                out.append(CGRect(x: x, y: y, width: r, height: 1))
            }
        }
        return out
    }

    var body: some View {
        let rs = Self.rects(path)
        Canvas { ctx, sz in
            let k = sz.width / size
            var p = Path()
            for r in rs {
                p.addRect(CGRect(x: r.minX * k, y: r.minY * k, width: r.width * k + 0.4, height: k + 0.4))
            }
            ctx.fill(p, with: .color(.black))
        }
    }
}


// MARK: restore and recover screens (PI-K50..K57)

/// Twelve word boxes, three per row (PI-K50). Pasting the whole phrase into any box spreads it across the boxes.
struct PhraseGrid: View {
    @Environment(\.theme) private var t
    @Binding var words: [String]
    var focus: FocusState<Int?>.Binding
    var flagged = false
    var onDone: () -> Void

    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }

    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; focus.wrappedValue = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        focus.wrappedValue = min(i + parts.count, 11)
    }

    private func box(_ i: Int) -> some View {
        HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 16, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.bbMono).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .focused(focus, equals: i)
                .onSubmit { if i < 11 { focus.wrappedValue = i + 1 } else if complete { onDone() } }
                .accessibilityLabel(String(localized: "Word \(i + 1)"))
                .accessibilityIdentifier(i == 0 ? "phrase" : "word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(minHeight: 44)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus.wrappedValue == i ? t.accent : flagged ? t.red.opacity(0.5) : t.cardBorder,
                                                                  lineWidth: focus.wrappedValue == i ? 2 : 0.5))
    }

    var body: some View {
        VStack(spacing: 8) {
            ForEach(0..<4, id: \.self) { r in
                HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } }
            }
        }
    }
}

private struct OptionCard<Content: View>: View {
    @Environment(\.theme) private var t
    let symbol: String, title: String, text: String
    @ViewBuilder let content: Content
    var body: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Label(title, systemImage: symbol).font(.headline)
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            content
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
}

/// PI-K53 "Trouble signing in?", with PI-K54 behind "Show my options" and PI-K55..K57 behind "Use my master key".
struct TroubleView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    let email: String
    let viaDevice: () -> Void
    @State private var step = 0   // 0 options, 1 dead end, 2 words, 3 new password

    var body: some View {
        switch step {
        case 1: DeadEndView(back: { step = 0 })
        case 2: RecoverWordsView(email: email, back: { step = 0 }, verified: { step = 3 })
        case 3: RecoverPasswordView(back: { step = 2 })
        default: options
        }
    }

    private var options: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Trouble signing in?").font(.largeTitle.bold())
                Text("Choose the option that applies to you.").font(.body).foregroundStyle(t.textSecondary)
                OptionCard(symbol: "key", title: String(localized: "I have my master key"),
                           text: String(localized: "The 12 words from account setup. Use them to set a new password.")) {
                    PrimaryButton(title: "Use my master key", id: "trouble-key") { step = 2 }
                }
                OptionCard(symbol: "iphone", title: String(localized: "I have another device signed in"),
                           text: String(localized: "Approve this iPhone from a signed-in device. No master key needed.")) {
                    Button { viaDevice() } label: { Text("Sign in with another device").font(.headline).frame(maxWidth: .infinity) }
                        .buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("trouble-device")
                }
                OptionCard(symbol: "xmark", title: String(localized: "I have neither"),
                           text: String(localized: "We'll explain what that means for your data.")) {
                    Button { step = 1 } label: { Text("Show my options").font(.headline).frame(maxWidth: .infinity) }
                        .buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("trouble-neither")
                }
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .authBack("Sign in", id: "trouble-back") { dismiss() }
    }
}

/// PI-K54: neither master key nor device.
struct DeadEndView: View {
    @Environment(\.theme) private var t
    let back: () -> Void
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("We cannot recover your account").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                LinkBanner(tone: .amber, icon: "shield", title: String(localized: "Beebeeb is zero-knowledge by design"),
                           text: String(localized: "We never see your password or your encryption keys. Without your master key or a signed-in device, we have no way to restore access to your data."))
                Text("Your files are encrypted with keys only you hold. Even with a court order we could not hand over your data in readable form.")
                    .font(.body).foregroundStyle(t.textSecondary)
                Text("What we can still do").font(.title3.bold())
                Text("We can't decrypt your files or reset your vault. We can help you close the account, confirm what was stored, and answer billing questions.")
                    .font(.body).foregroundStyle(t.textSecondary)
                Link(destination: URL(string: "mailto:support@beebeeb.io")!) {
                    Label("support@beebeeb.io", systemImage: "envelope").underline()
                }.foregroundStyle(t.text)
                Text("Include the account email. Never send us your master key: it is useless to us and dangerous to send.")
                    .font(.footnote).foregroundStyle(t.textTertiary)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .safeAreaInset(edge: .bottom) {
            Button(action: back) { Text("Back to recovery options").font(.headline).frame(maxWidth: .infinity) }
                .buttonStyle(OutlineButtonStyle()).tint(t.text).padding(.horizontal, 20).padding(.vertical, 10)
                .accessibilityIdentifier("deadend-back")
        }
        .authBack("Recovery options", id: "deadend-nav", action: back)
    }
}

/// PI-K52: the lost-key path from "Set up this device".
struct LostKeyView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    private static let web = "https://app.beebeeb.io"
    private func row(_ symbol: String, _ title: String, _ text: String, red: Bool, path: String) -> some View {
        Link(destination: URL(string: Self.web + path)!) {
            HStack(spacing: 12) {
                Image(systemName: symbol).frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body)
                    Text(text).font(.subheadline).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary)
            }.foregroundStyle(red ? t.redText : t.text).padding(14)
        }
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("We can't restore your keys").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                Text("Beebeeb never holds your keys, so without your master key nothing here can be opened. This is what we can do.")
                    .font(.body).foregroundStyle(t.textSecondary)
                VStack(spacing: 0) {
                    row("clock", String(localized: "Cancel billing"), String(localized: "Files stay, still locked."), red: false, path: "/settings/billing")
                    Divider()
                    row("trash", String(localized: "Erase all files"), String(localized: "Takes 72 hours; cancel any time."), red: true, path: "/settings/account")
                    Divider()
                    row("xmark", String(localized: "Delete the account"), String(localized: "Removes the account and its files."), red: true, path: "/settings/account")
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                LinkBanner(tone: .amber, icon: "envelope", title: String(localized: "Questions about billing or closing the account"),
                           text: String(localized: "Write to support@beebeeb.io with the account email. Never send your master key."))
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .safeAreaInset(edge: .bottom) {
            Button { dismiss() } label: { Text("I found my master key").font(.headline).frame(maxWidth: .infinity) }
                .buttonStyle(OutlineButtonStyle()).tint(t.text).padding(.horizontal, 20).padding(.vertical, 10)
                .accessibilityIdentifier("lost-found")
        }
        .authBack("Set up this device", id: "lost-back") { dismiss() }
    }
}

/// PI-K55/K56: email and the 12 words; verified before the new-password step.
struct RecoverWordsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State var email: String
    @State private var words = Array(repeating: "", count: 12)
    @State private var wrong = false
    @State private var showNone = false
    @FocusState private var focus: Int?
    let back: () -> Void
    let verified: () -> Void
    init(email: String, back: @escaping () -> Void, verified: @escaping () -> Void) {
        _email = State(initialValue: email); self.back = back; self.verified = verified
    }
    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
    private var complete: Bool { !email.isEmpty && !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }

    private func go() {
        guard complete, !app.busy else { return }
        Task {
            wrong = false
            let ok = await app.recoverVerify(email: email.trimmingCharacters(in: .whitespaces), phrase: phrase.lowercased())
            if ok { verified() } else if app.error?.contains("master key") == true { wrong = true }
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Recover with your master key").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                Text("Enter your email and your master key (12 words).").font(.body).foregroundStyle(t.textSecondary)
                if wrong {
                    LinkBanner(tone: .red, icon: "exclamationmark.circle", title: AppModel.wrongWordsCopy,
                               text: String(localized: "Check them against what you saved. Nothing was changed, and your password is as it was."))
                } else { ErrorLine(text: app.error) }
                BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                    .keyboardType(.emailAddress).textContentType(.username)
                PhraseGrid(words: $words, focus: $focus, flagged: wrong, onDone: go)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: Space.sm) {
                PrimaryButton(title: "Verify master key", systemImage: "key", busy: app.busy, id: "recover-verify", action: go).disabled(!complete)
                Button("I don't have it", action: back).font(.subheadline).foregroundStyle(t.textSecondary)
                    .frame(minHeight: 44).accessibilityIdentifier("recover-none")
            }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
        .authBack("Recovery options", id: "recover-words-back", action: back)
        .onAppear { app.error = nil }
    }
}

/// PI-K57: the master key was verified; choose a new password.
struct RecoverPasswordView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var pw = ""
    @State private var confirm = ""
    @State private var reveal = false
    let back: () -> Void
    private var ok: Bool { pw.count >= app.minPassword && pw == confirm }

    private func go() { guard ok, !app.busy else { return }; Task { await app.recoverSetPassword(pw) } }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Set a new password").font(.largeTitle.bold())
                Text("Your master key was verified. Choose a strong password for your account.").font(.body).foregroundStyle(t.textSecondary)
                BBField(label: "New password", icon: "lock", text: $pw, secure: true, reveal: reveal, id: "new-password") {
                    Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
                        .accessibilityLabel(reveal ? String(localized: "Hide password") : String(localized: "Show password"))
                }.textContentType(.newPassword)
                BBField(label: "Confirm password", icon: "lock", text: $confirm, secure: true, reveal: reveal, id: "confirm-password", onSubmit: go) { EmptyView() }
                    .textContentType(.newPassword)
                if !confirm.isEmpty && pw != confirm {
                    Text("The passwords don't match.").font(.footnote).foregroundStyle(t.redText)
                } else if !pw.isEmpty && pw.count < app.minPassword {
                    Text("Use at least \(app.minPassword) characters.").font(.footnote).foregroundStyle(t.textTertiary)
                }
                ErrorLine(text: app.error)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: "Set new password", busy: app.busy, id: "recover-set", action: go).disabled(!ok)
                .padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
        .authBack("Back", id: "recover-pw-back", action: back)
    }
}
