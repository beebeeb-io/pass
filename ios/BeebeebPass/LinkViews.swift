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

private struct LinkBanner: View {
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
