import SwiftUI

/// Amber action button with a leading icon: same height (50) and corner radius (Radius.xl) as PrimaryButton / PI-A02's primary button.
struct ContinueButton: View {
    @Environment(\.theme) private var t
    let title: String
    var icon: String? = nil
    var busy = false
    var dimmed = false
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy { ProgressView().tint(t.accentTextOn) } else {
                    Label { Text(title).font(.system(size: 17, weight: .semibold)) } icon: {
                        if let icon { Image(systemName: icon).font(.system(size: 15)) }
                    }
                }
            }
            .frame(maxWidth: .infinity).frame(height: 50)
            .foregroundStyle(t.accentTextOn)
            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
            .compositingGroup().opacity(dimmed ? 0.5 : 1)
        }
        .allowsHitTesting(!dimmed).disabled(busy).accessibilityIdentifier(id)
    }
}

/// Calm or red notice (PI-A06 / PI-A05 / PI-02b): icon, bold title, one line of body.
struct ContinueNotice: View {
    @Environment(\.theme) private var t
    let title: String
    let text: String
    var red = false
    var icon = "info.circle"
    var id = "notice"
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon).font(.system(size: 16)).foregroundStyle(red ? t.red : t.textSecondary).padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 13, weight: .semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                Text(text).font(.system(size: 12.5)).lineSpacing(2).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 11).padding(.horizontal, 13).frame(maxWidth: .infinity, alignment: .leading)
        .background(red ? t.red.opacity(0.14) : t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// PI-A02's top block: the "Continue as" card shown above "Sign in with another device".
struct DriveContinueCard: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.colorScheme) private var scheme
    let card: DriveCard
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            HStack(spacing: 12) {
                Text(card.initial).font(.system(size: 15, weight: .semibold)).foregroundStyle(Color.oklch(0.18, 0.010, 70))
                    .frame(width: 40, height: 40)
                    .background(scheme == .dark ? Color.oklch(0.65, 0.06, 250) : Color.oklch(0.88, 0.05, 250), in: Circle())
                VStack(alignment: .leading, spacing: 1) {
                    (Text("Continue as\n") + Text(card.email)).font(.system(size: 17, weight: .semibold)).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                    Text("Signed in to Drive on this iPhone").font(.system(size: 12)).foregroundStyle(t.textTertiary)
                }
                Spacer(minLength: 0)
            }
            .accessibilityElement(children: .ignore).accessibilityLabel("Continue as \(card.email)")
            .accessibilityHint("Signed in to Drive on this iPhone")
            ContinueButton(title: card.faceID ? "Continue with Face ID" : "Continue", icon: card.faceID ? "faceid" : nil, id: "continue-drive") {
                Task { await app.continueAsDrive() }
            }
        }
        .padding(14)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityElement(children: .contain).accessibilityIdentifier("drive-card")
    }
}

/// PI-A04 prompting, PI-A05 failed, PI-A06 cancelled, plus offline and not enabled. Full-screen, no logic: it calls the AppModel.
struct ContinueAsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t

    private var card: DriveCard? { app.driveCard }
    private var faceID: Bool { card?.faceID ?? true }
    private var email: String { card?.email ?? "" }
    private var state: ContinueState { app.continueState }
    private var retry: Bool { state == .failed || state == .cancelled }

    private var buttonTitle: String {
        if retry { return faceID ? "Try Face ID again" : "Try again" }
        return faceID ? "Continue with Face ID" : "Continue"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Button { app.cancelContinue() } label: { Label("Sign in", systemImage: "chevron.left").font(.system(size: 17)) }
                .foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("continue-back")
            VStack(spacing: Space.md) {
                ZStack {
                    Circle().inset(by: 1.5).stroke(t.cardBorder, lineWidth: 3)
                    Circle().inset(by: 1.5).trim(from: 0, to: state == .failed ? 0.01 : (state == .offline || state == .notEnabled) ? 1 : 0.7)
                        .stroke(state == .failed ? t.red : (state == .offline || state == .notEnabled) ? t.textSecondary : t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                    Image(systemName: state == .notEnabled ? "info.circle" : faceID ? "faceid" : "lock").font(.system(size: state == .notEnabled ? 42 : faceID ? 36.5 : 46, weight: .light)).foregroundStyle(t.text)
                }.frame(width: 104, height: 104).accessibilityHidden(true).padding(.bottom, 6)
                VStack(spacing: 6) {
                Text("Continue as \(email)").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                    .multilineTextAlignment(.center).minimumScaleFactor(0.5).lineLimit(2)
                    .accessibilityIdentifier("continue-title")
                Text(state == .notEnabled ? "Pass joins your Beebeeb account on this iPhone."
                     : faceID ? "Pass joins your Beebeeb account on this iPhone. Confirm with Face ID first: it never happens silently."
                              : "Pass joins your Beebeeb account on this iPhone. Confirm with your iPhone passcode first: it never happens silently.")
                    .font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                }
                banner
            }.frame(maxWidth: .infinity).padding(.top, Space.xl - Space.md)
            Spacer()
            if state == .notEnabled {
                ContinueButton(title: "Use another way to sign in", id: "continue-other-way") { app.cancelContinue() }
            } else {
                VStack(spacing: 6) {
                    ContinueButton(title: buttonTitle, icon: faceID ? "faceid" : nil, busy: state == .working,
                                   dimmed: state == .offline, id: "continue-retry") { Task { await app.continueAsDrive() } }
                    Button { app.cancelContinue() } label: {
                        Text("Use another way to sign in").font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 34)
                            .contentShape(RoundedRectangle(cornerRadius: Radius.lg))
                    }.foregroundStyle(t.textSecondary).accessibilityIdentifier("continue-other-way")
                }
            }
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
        .background(t.surface.ignoresSafeArea())
        .accessibilityElement(children: .contain).accessibilityIdentifier("continue-as-screen")
    }

    @ViewBuilder private var banner: some View {
        switch state {
        case .failed:
            ContinueNotice(title: faceID ? "Face ID did not recognize you" : "That passcode didn't match", text: "Nothing was signed in. Try again, or sign in another way.", red: true, id: "continue-notice")
        case .cancelled:
            ContinueNotice(title: faceID ? "You cancelled Face ID" : "You cancelled", text: "Nothing was signed in. You can try again or choose another way.", id: "continue-notice")
        case .offline:
            ContinueNotice(title: "You're offline", text: "Connect to sign in. Nothing was sent.", icon: "icloud.slash", id: "continue-notice")
        case .notEnabled:
            ContinueNotice(title: "Beebeeb Pass isn't turned on for this account", text: "Nothing was signed in.", id: "continue-notice")
        default: EmptyView()
        }
    }
}
