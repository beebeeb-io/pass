import BeebeebWide
import SwiftUI

/// The line above the list when the plan has ended: read only, or offline on this iPhone. First card in the list, under
/// the search field, with its buttons under the text (`PI-X01`, `PI-X02`, `PI-X02m`).
struct PlanLine: View {
    @EnvironmentObject var app: AppModel
    @ObservedObject private var access = PassAccessStore.shared
    @Environment(\.theme) private var t
    @Environment(\.accountPush) private var push
    @State private var reads: ReadsRequest?

    var body: some View {
        Group {
            if access.state == .readOnly { card(readOnly) } else if access.state == .offline { card(offline) }
        }
        .readsGate($reads)
    }

    private var readOnly: (title: String, text: String) {
        var text = String(localized: "Your plan has ended. You can open, copy and fill everything, but not add or change.")
        if let day = Self.syncEnds(access.syncEndsAt) { text += " " + String(localized: "Sync stops on \(day).") }
        return (String(localized: "Read only"), text)
    }

    private var offline: (title: String, text: String) {
        (String(localized: "Works offline on this \(BBDevice.word)"),
         String(localized: "Your plan has ended, so nothing syncs any more. Everything here stays."))
    }

    /// "19 February", with the year only when it is another year.
    private static func syncEnds(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let withFraction = ISO8601DateFormatter()
        withFraction.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let plain = ISO8601DateFormatter()
        plain.formatOptions = [.withInternetDateTime]
        guard let d = withFraction.date(from: raw) ?? plain.date(from: raw), d > Date() else { return nil }
        let f = DateFormatter()
        f.locale = Locale.current
        let sameYear = Calendar.current.component(.year, from: d) == Calendar.current.component(.year, from: Date())
        f.setLocalizedDateFormatFromTemplate(sameYear ? "dMMMM" : "dMMMMy")
        return f.string(from: d)
    }

    @ViewBuilder private func card(_ c: (title: String, text: String)) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: access.state == .offline ? "icloud.slash" : "info.circle").font(.callout).foregroundStyle(t.textSecondary).padding(.top, 1).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(c.title).font(.footnote.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                    Text(c.text).font(.footnote).lineSpacing(2).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 8) {
                Button("Choose a plan") { app.choosePlan() }
                    .buttonStyle(PlanLineButton(main: true)).accessibilityIdentifier("plan-choose")
                if access.state == .offline {
                    Button("Export") { push(.export) }
                        .buttonStyle(PlanLineButton()).accessibilityIdentifier("plan-export")
                    Menu {
                        Button("Check again", systemImage: "arrow.clockwise") { Task { await app.askPlan() } }.accessibilityIdentifier("plan-check-again")
                        Button("Use without an account", systemImage: "icloud.slash") {
                            reads = ReadsRequest(title: String(localized: "Use without an account")) { app.goingOffline = true }
                        }.accessibilityIdentifier("plan-use-offline")
                    } label: {
                        Image(systemName: "ellipsis").font(.footnote.weight(.semibold)).foregroundStyle(t.text).frame(width: 32, height: 28).background(t.card, in: RoundedRectangle(cornerRadius: 9)).padding(.vertical, 8).contentShape(Rectangle())
                    }
                    .accessibilityLabel(Text("More"))
                    .accessibilityIdentifier("plan-more")
                }
            }
            .padding(.leading, 28).padding(.bottom, -8)
        }
        .padding(.vertical, 11).padding(.horizontal, 13).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .contain).accessibilityIdentifier("plan-line")
    }
}

/// The buttons of the plan's line: 28 pt high as drawn, 44 pt to touch.
private struct PlanLineButton: ButtonStyle {
    @Environment(\.theme) private var t
    var main = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.footnote.weight(.semibold)).foregroundStyle(main ? t.accentTextOn : t.text)
            .padding(.horizontal, 12).frame(minHeight: 28)
            .background(main ? t.accent : t.card, in: RoundedRectangle(cornerRadius: 9))
            .opacity(configuration.isPressed ? 0.8 : 1)
            .padding(.vertical, 8).contentShape(Rectangle())
    }
}

/// Offline and no vault has a copy here: the tab's whole page (`PI-X04`, `PI-X04t`).
struct NoCopyView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var reads: ReadsRequest?
    @State private var busy = false
    @State private var err: String?
    @State private var confirmSignOut = false
    @State private var travel = false
    @State private var settings = false

    var body: some View {
        ScrollView {
            VStack(alignment: .center, spacing: Space.lg) {
                VStack(spacing: Space.sm) {
                    Image(systemName: "iphone").font(.title2).foregroundStyle(t.text).frame(width: 52, height: 52).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityHidden(true)
                    Text("Nothing on this \(BBDevice.word) yet").font(.title3.weight(.semibold)).foregroundStyle(t.text)
                        .fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.center)
                    Text("Your plan has ended, so Pass no longer syncs. Choose a plan, or get one copy of your vaults.")
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.center)
                }
                if travel {
                    HStack(spacing: 10) {
                        Image(systemName: "airplane").foregroundStyle(t.textSecondary).accessibilityHidden(true)
                        Text("Travel mode is on, so some vaults are hidden.")
                            .font(.footnote).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 0)
                        Button("Turn off") { settings = true }.font(.footnote.weight(.semibold)).buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("no-copy-travel")
                    }
                    .padding(12).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                }
                VStack(spacing: 6) {
                    Button("Choose a plan") { app.choosePlan() }
                        .buttonStyle(.main(wide: true)).accessibilityIdentifier("no-copy-choose")
                    Button {
                        reads = ReadsRequest(title: String(localized: "Get a copy")) {
                            busy = true
                            err = await app.copyEverything()
                            busy = false
                        }
                    } label: { HStack(spacing: 8) { if busy { ProgressView() }; Text("Get a copy") }.font(.headline).frame(maxWidth: .infinity) }
                    .buttonStyle(OutlineButtonStyle()).tint(t.text)
                    .disabled(busy).accessibilityIdentifier("no-copy-get")
                    ErrorLine(text: err).accessibilityIdentifier("no-copy-error")
                    Button("Sign out") { confirmSignOut = true }
                        .buttonStyle(.plain).font(.headline).foregroundStyle(t.textSecondary).frame(minHeight: 44).accessibilityIdentifier("no-copy-sign-out")
                }
            }
            .padding(Space.lg).frame(maxWidth: .infinity).bbColumn()
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .readsGate($reads)
        .alert("Sign out of Pass?", isPresented: $confirmSignOut) {
            Button("Sign out", role: .destructive) { Task { await app.signOut() } }.accessibilityIdentifier("no-copy-sign-out-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("no-copy-sign-out-cancel")
        } message: {
            Text(verbatim: [app.signOutText(String(localized: "To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device.")),
                            UnsavedLogins.signOutNote].compactMap { $0 }.joined(separator: "\n\n"))
        }
        .bbSheet(isPresented: $settings, onDismiss: checkTravel) {
            NavigationStack {
                TravelView().toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { settings = false } } }
            }.environmentObject(app).toggleStyle(BBSwitchStyle())
            .bbSheetSize()
        }
        .task { await checkTravel() }
        .accessibilityIdentifier("no-copy")
    }

    private func checkTravel() {
        Task {
            let s = app.session
            let on = await Task.detached { s.travelIsOn() }.value
            guard !Task.isCancelled else { return }
            travel = on == true
        }
    }
}

/// A thing that needs the reads open on an offline account: the password is asked first, the server opens them, then it runs.
struct ReadsRequest: Identifiable {
    let id = UUID()
    let title: String
    let then: @MainActor () async -> Void
}

private struct ReadsRefusal: Identifiable {
    let id = UUID()
    let title: String
    let text: String
}

private struct ReadsGate: ViewModifier {
    @EnvironmentObject var app: AppModel
    @Binding var request: ReadsRequest?
    @State private var gate: IdentityRequest?
    @State private var refusal: ReadsRefusal?

    func body(content: Content) -> some View {
        content
            .onChange(of: request?.id) { _, id in
                guard id != nil, let r = request else { return }
                request = nil
                if !app.syncStopped || PassAccessStore.readsOpen {
                    Task { await r.then() }
                } else {
                    gate = IdentityRequest(sheetId: "reauth-reads", title: r.title,
                                           message: String(localized: "Confirm it's you with your password."),
                                           button: String(localized: "Continue")) { token in
                        if let t = token, let e = await app.openReads(t) {
                            refusal = ReadsRefusal(title: r.title, text: e)
                            return
                        }
                        await r.then()
                    }
                }
            }
            .identityGate($gate)
            .alert(refusal?.title ?? "", isPresented: Binding(get: { refusal != nil }, set: { if !$0 { refusal = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(verbatim: refusal?.text ?? "")
            }
    }
}

extension View {
    /// Runs a `ReadsRequest`, asking for the password and opening the reads when the account is offline.
    func readsGate(_ r: Binding<ReadsRequest?>) -> some View { modifier(ReadsGate(request: r)) }
}

/// In an open editor when a save was refused: what was typed is still there.
struct PlanRefusedNotice: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "info.circle").font(.callout).foregroundStyle(t.textSecondary).padding(.top, 1).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text("Not saved").font(.footnote.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                Text("Your plan has ended. What you typed is still here: copy it, or choose a plan and save again.")
                    .font(.footnote).lineSpacing(2).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                Button("Choose a plan") { app.choosePlan() }
                    .buttonStyle(.main(wide: false)).padding(.top, 6).accessibilityIdentifier("not-saved-choose")
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 11).padding(.horizontal, 13).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .contain).accessibilityIdentifier("not-saved")
    }
}

/// What an export (its alert) and Go offline (its report) say when not every file could be fetched.
enum MissingFiles {
    static func title(_ n: Int) -> String {
        n == 1 ? String(localized: "Exported, 1 file is missing") : String(localized: "Exported, \(n) files are missing")
    }

    static func text(_ names: [String]) -> String {
        String(localized: "\(list(names)) could not be fetched. Everything else is in the file.")
    }

    /// The same after Go offline.
    static func copyText(_ names: [String]) -> String {
        String(localized: "\(list(names)) could not be fetched. Everything else is in the copy.")
    }

    private static func list(_ names: [String]) -> String {
        let list: String
        if names.count <= 1 {
            list = names.first ?? ""
        } else if names.count <= 3 {
            list = names.dropLast().joined(separator: ", ") + " and " + (names.last ?? "")
        } else {
            list = names.prefix(3).joined(separator: ", ") + " and \(names.count - 3) more"
        }
        return list
    }
}
