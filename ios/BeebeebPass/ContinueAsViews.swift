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
                    Label { Text(title).font(.headline).multilineTextAlignment(.center) } icon: {
                        if let icon { Image(systemName: icon).font(.subheadline).accessibilityHidden(true) }
                    }
                }
            }
            .padding(.vertical, 6).padding(.horizontal, 12)
            .frame(maxWidth: .infinity).frame(minHeight: 50)
            .foregroundStyle(t.accentTextOn)
            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
            .compositingGroup().opacity(dimmed ? 0.5 : 1)
        }
        .allowsHitTesting(!dimmed).disabled(busy).accessibilityLabel(title).accessibilityIdentifier(id)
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
            Image(systemName: icon).font(.callout).foregroundStyle(red ? t.red : t.textSecondary).padding(.top, 1).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.footnote.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                Text(text).font(.footnote).lineSpacing(2).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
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
    @ScaledMetric(relativeTo: .subheadline) private var avatar: CGFloat = 40
    let card: DriveCard
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            HStack(spacing: 12) {
                Text(card.initial).font(.subheadline.weight(.semibold)).foregroundStyle(Color.oklch(0.18, 0.010, 70))
                    .frame(width: avatar, height: avatar)
                    .background(scheme == .dark ? Color.oklch(0.65, 0.06, 250) : Color.oklch(0.88, 0.05, 250), in: Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text("Continue as\n\(card.email)", comment: "Sign-in card; the value is the account's email address, on its own line")
                        .font(.headline).fixedSize(horizontal: false, vertical: true)
                    Text("Signed in to Drive on this iPhone").font(.caption).foregroundStyle(t.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .accessibilityElement(children: .ignore).accessibilityLabel(Text("Continue as \(card.email)"))
            .accessibilityValue(Text("Signed in to Drive on this iPhone"))
            ContinueButton(title: card.faceID ? String(localized: "Continue with Face ID") : String(localized: "Continue"), icon: card.faceID ? "faceid" : nil, id: "continue-drive") {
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
    @Environment(\.dynamicTypeSize) private var typeSize

    private var buttonTitle: String {
        if retry { return faceID ? String(localized: "Try Face ID again") : String(localized: "Try again") }
        return faceID ? String(localized: "Continue with Face ID") : String(localized: "Continue")
    }

    var body: some View {
        FillOrScroll { VStack(alignment: .leading, spacing: Space.md) {
            Button { app.cancelContinue() } label: { Label("Sign in", systemImage: "chevron.left").frame(minHeight: 44).contentShape(Rectangle()) }
                .foregroundStyle(t.text).padding(.vertical, -11).padding(.top, Space.lg)
                .accessibilityLabel(Text("Back to Sign in", comment: "VoiceOver: the back button of the Continue as screen"))
                .accessibilityIdentifier("continue-back")
            VStack(spacing: Space.md) {
                ZStack {
                    Circle().inset(by: 1.5).stroke(t.cardBorder, lineWidth: 3)
                    Circle().inset(by: 1.5).trim(from: 0, to: state == .failed ? 0.01 : (state == .offline || state == .notEnabled) ? 1 : 0.7)
                        .stroke(state == .failed ? t.red : (state == .offline || state == .notEnabled) ? t.textSecondary : t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                    Image(systemName: state == .notEnabled ? "info.circle" : faceID ? "faceid" : "lock").font(.largeTitle.weight(.light)).imageScale(.large).foregroundStyle(t.text)
                }.frame(width: 104, height: 104).accessibilityHidden(true).padding(.bottom, 6)
                VStack(spacing: 6) {
                Text("Continue as \(email)").font(.largeTitle.bold())
                    .multilineTextAlignment(.center).minimumScaleFactor(0.5).lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader).accessibilityIdentifier("continue-title")
                Text(state == .notEnabled ? "Pass joins your Beebeeb account on this iPhone."
                     : faceID ? "Pass joins your Beebeeb account on this iPhone. Confirm with Face ID first: it never happens silently."
                              : "Pass joins your Beebeeb account on this iPhone. Confirm with your iPhone passcode first: it never happens silently.")
                    .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                }
                banner
            }.frame(maxWidth: .infinity).padding(.top, Space.xl - Space.md)
            Spacer(minLength: Space.md)
            if state == .notEnabled {
                VStack(spacing: 6) {
                    ContinueButton(title: String(localized: "Choose a plan"), id: "continue-choose-plan") { app.cancelContinue() }
                    Button { app.continueUseOffline() } label: {
                        Text("Use offline").font(.headline).multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity).frame(minHeight: 44)
                            .contentShape(RoundedRectangle(cornerRadius: Radius.lg))
                    }.foregroundStyle(t.textSecondary).accessibilityIdentifier("continue-use-offline")
                }
            } else {
                VStack(spacing: 6) {
                    ContinueButton(title: buttonTitle, icon: faceID ? "faceid" : nil, busy: state == .working,
                                   dimmed: state == .offline, id: "continue-retry") { Task { await app.continueAsDrive() } }
                    Button { app.cancelContinue() } label: {
                        Text("Use another way to sign in").font(.headline).multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity).frame(minHeight: 44)
                            .contentShape(RoundedRectangle(cornerRadius: Radius.lg))
                    }.foregroundStyle(t.textSecondary).accessibilityIdentifier("continue-other-way")
                }
            }
        }
        .padding(.horizontal, 20).padding(.bottom, 12) }
        .background(t.surface.ignoresSafeArea())
        .accessibilityElement(children: .contain).accessibilityIdentifier("continue-as-screen")
    }

    @ViewBuilder private var banner: some View {
        switch state {
        case .failed:
            ContinueNotice(title: faceID ? String(localized: "Face ID did not recognize you") : String(localized: "That passcode didn't match"), text: String(localized: "Nothing was signed in. Try again, or sign in another way."), red: true, id: "continue-notice")
        case .cancelled:
            ContinueNotice(title: faceID ? String(localized: "You cancelled Face ID") : String(localized: "You cancelled", comment: "Continue as: the passcode sheet was dismissed"), text: String(localized: "Nothing was signed in. You can try again or choose another way."), id: "continue-notice")
        case .offline:
            ContinueNotice(title: String(localized: "You're offline"), text: String(localized: "Connect to sign in. Nothing was sent."), icon: "icloud.slash", id: "continue-notice")
        case .notEnabled:
            ContinueNotice(title: String(localized: "You're signed in to Beebeeb, but Pass sync needs a plan."), text: String(localized: "Choose a plan to sync, or use Pass offline. Nothing was signed in to Pass."), id: "continue-notice")
        default: EmptyView()
        }
    }
}

/// Signed in with email and password on an account with no plan (journey map B, section 3): the paywall comes before
/// "Set up this device". A plan leads on to the key restore. So does "Open my passwords", without one: an account whose
/// plan ended keeps reading and exporting its passwords (the server refuses only writes, and a refused write shows the plans).
struct PlanGateView: View {
    @EnvironmentObject var app: AppModel
    @StateObject private var m: UpgradeModel
    @Environment(\.theme) private var t
    /// The account has vaults to open (nil: not asked yet).
    @State private var hasPasswords: Bool?
    init(app: AppModel) {
        let model = UpgradeModel(app: app)
        model.refusedWrite = true   // a purchase only closes the paywall; here that is the onChange below
        _m = StateObject(wrappedValue: model)
    }
    var body: some View {
        NavigationStack {
            PaywallStep(m: m, store: app.plans, close: { Task { await app.signOut() } }, onContinue: { app.error = nil; app.planGate = false })
                .padding(.horizontal, 20).padding(.bottom, 12)
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    VStack(spacing: 0) {
                        if hasPasswords == true {
                            Button { Self.openPasswords(app) } label: {
                                VStack(spacing: 2) {
                                    Text("Open my passwords").font(.headline).foregroundStyle(t.text)
                                    Text("Read and export them without a plan. Changes need one.").font(.footnote).foregroundStyle(t.textSecondary)
                                }
                                .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity).frame(minHeight: 44).contentShape(Rectangle())
                            }.buttonStyle(.plain).accessibilityIdentifier("paywall-open-passwords")
                        }
                        Button { Task { await app.signOut(); app.showSignIn = false; app.startLocalSetup() } } label: {
                            Text("Use offline").font(.headline).multilineTextAlignment(.center)
                                .frame(maxWidth: .infinity).frame(minHeight: 44)
                                .contentShape(RoundedRectangle(cornerRadius: Radius.lg))
                        }.foregroundStyle(t.textSecondary).accessibilityIdentifier("paywall-use-offline")
                    }
                    .padding(.horizontal, 20).background(t.surface)
                }
        }
        .onChange(of: app.plans.delivered) { _, _ in app.planGate = false }   // the server took the purchase: keys next
        .task {
            let f = app.fetch
            let reply = await Task.detached { f.currentToken.flatMap { try? f.request(method: "GET", path: "/v1/pass/vaults", body: nil, token: $0) } }.value
            hasPasswords = Self.offersPasswords(reply)
        }
        .accessibilityIdentifier("plan-gate")
    }

    /// On to the key restore, still signed in. Nothing is bought and nothing is written.
    static func openPasswords(_ app: AppModel) { app.error = nil; app.planGate = false }

    /// False only when the server says there is no vault (a new account: nothing to open). The rows need no key to count.
    static func offersPasswords(_ reply: HttpReply?) -> Bool {
        guard let reply, reply.status == 200, let o = try? JSONSerialization.jsonObject(with: Data(reply.body.utf8)) as? [String: Any],
              let vaults = o["vaults"] as? [Any] else { return true }
        return !vaults.isEmpty
    }
}
