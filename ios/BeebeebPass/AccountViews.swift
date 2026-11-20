import SwiftUI

/// Bottom confirm card shared by the destructive confirms (PI-A56, A57, A57a).
struct ConfirmCard: View {
    @Environment(\.theme) private var t
    let title: String, message: String, action: String, id: String
    let cancel: () -> Void, confirm: () -> Void
    var body: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.35).ignoresSafeArea().onTapGesture(perform: cancel)
            VStack(alignment: .leading, spacing: 10) {
                Text(title).font(.system(size: 20, weight: .bold))
                Text(message).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                HStack(spacing: 12) {
                    Button(action: cancel) {
                        Text("Cancel").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.text)
                            .frame(maxWidth: .infinity).frame(height: 50)
                            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    }.accessibilityIdentifier("\(id)-cancel")
                    Button(action: confirm) {
                        Text(action).font(.system(size: 17, weight: .semibold)).foregroundStyle(.white)
                            .frame(maxWidth: .infinity).frame(height: 50)
                            .background(Color(red: 0.93, green: 0.25, blue: 0.27), in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.accessibilityIdentifier("\(id)-confirm")
                }.padding(.top, 6)
            }.padding(18).background(t.surface, in: RoundedRectangle(cornerRadius: 28)).padding(.horizontal, 12).padding(.bottom, 8)
        }
    }
}

private struct Card<C: View>: View {
    @Environment(\.theme) private var t
    @ViewBuilder let content: () -> C
    var body: some View {
        VStack(spacing: 0, content: content)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
}

private struct AcctRow: View {
    @Environment(\.theme) private var t
    let icon: String, title: String
    var sub: String?, value: String?, chevron = false, red = false
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: icon).frame(width: 22).foregroundStyle(red ? t.redText : t.textSecondary)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 17)).foregroundStyle(red ? t.redText : t.text)
                if let sub { Text(sub).font(.system(size: 13)).foregroundStyle(t.textSecondary) }
            }
            Spacer()
            if let value { Text(value).font(.system(size: 17)).foregroundStyle(t.textSecondary) }
            if chevron { Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary) }
        }.padding(.horizontal, 14).frame(minHeight: 44).contentShape(Rectangle())
    }
}

private func sectionHeader(_ s: String, _ t: Theme) -> some View {
    Text(s.uppercased()).font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.top, 8).padding(.leading, 16)
}
private func footnote(_ s: String, _ t: Theme) -> some View {
    Text(s).font(.system(size: 13)).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
}
private func screenTitle(_ s: String) -> some View {
    Text(s).font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, 6)
}

/// PI-A51: the account profile and the products it signs in to.
struct AccountView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                screenTitle("Account")
                Card {
                    HStack(spacing: 12) {
                        Text(String(app.email.prefix(2)).uppercased()).font(.system(size: 20, weight: .semibold))
                            .frame(width: 56, height: 56).background(t.tile, in: Circle())
                        VStack(alignment: .leading, spacing: 3) {
                            Text(app.email).font(.system(size: 14, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
                                .accessibilityIdentifier("account-email")
                            Text("Beebeeb account").font(.system(size: 13)).foregroundStyle(t.textSecondary)
                        }
                        Spacer()
                    }.padding(14)
                }
                sectionHeader("Recovery", t)
                Card { AcctRow(icon: "key", title: "Recovery phrase", sub: "Shown once at sign-up") }
                footnote("We can't show it again. Keep your 12 words on paper or in a password manager.", t)
                sectionHeader("This account uses", t)
                Card {
                    AcctRow(icon: "key", title: "Pass", value: "This app")
                }
                footnote("One account and one phrase for every product; each keeps its own encryption keys.", t)
                sectionHeader("Pass", t)
                Card {
                    NavigationLink { SecurityView() } label: { AcctRow(icon: "lock.shield", title: "Sign-in and devices", chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("account-security")
                }
            }.padding(.horizontal, 16).padding(.bottom, 150)
        }
        .background(t.surface).navigationTitle("Settings").navigationBarTitleDisplayMode(.inline)
    }
}

/// PI-A52 / A57 / A57a: sign-in and devices, sign out, delete.
struct SecurityView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var count: Int?
    @State private var confirm: Confirm?
    @State private var err: String?
    @State private var deleting = false
    enum Confirm { case pass, all }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                screenTitle("Sign-in and devices")
                sectionHeader("Devices", t)
                Card {
                    NavigationLink { DevicesView() } label: {
                        AcctRow(icon: "iphone", title: "Devices and sessions", value: count.map(String.init), chevron: true)
                    }.buttonStyle(.plain).accessibilityIdentifier("security-devices")
                }
                sectionHeader("Sign out", t)
                Card {
                    Button { confirm = .pass } label: { AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of Pass", red: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("security-sign-out")
                    Divider().overlay(t.separator).padding(.leading, 54)
                    Button { confirm = .all } label: {
                        AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of all Beebeeb apps", sub: "On every device", red: true)
                    }.buttonStyle(.plain).accessibilityIdentifier("security-sign-out-all")
                }
                footnote("Signing out of Pass signs out Pass on this iPhone only. The other Beebeeb apps stay signed in.", t)
                ErrorLine(text: err).padding(.horizontal, 16)
                sectionHeader("Delete", t)
                Card {
                    NavigationLink { DeleteInfoView() } label: { AcctRow(icon: "trash", title: "Delete your Beebeeb account", chevron: true, red: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("security-delete")
                }
                footnote("Permanently destroys your encryption keys and all data. This cannot be undone.", t)
            }.padding(.horizontal, 16).padding(.bottom, 150)
        }
        .background(t.surface).navigationTitle("Account").navigationBarTitleDisplayMode(.inline)
        .overlay {
            if let c = confirm {
                ConfirmCard(
                    title: c == .pass ? "Sign out of Pass?" : "Sign out of all Beebeeb apps?",
                    message: c == .pass
                        ? "Your vault and keys are removed from this iPhone. Your data stays encrypted on Beebeeb; signing in again opens it."
                        : "This signs out every Beebeeb app on every device, this iPhone included. Your data stays encrypted on Beebeeb; signing in again opens it.",
                    action: "Sign out", id: "security-confirm",
                    cancel: { confirm = nil },
                    confirm: {
                        confirm = nil
                        Task {
                            if c == .all {
                                let s = app.session
                                do { try await Task.detached { try s.revokeAll() }.value }
                                catch { err = AppModel.message(error); return }
                            }
                            await app.signOut()
                        }
                    })
            }
        }
        .animation(.easeOut(duration: 0.2), value: confirm)
        .task {
            let s = app.session
            if let j = try? await Task.detached(operation: { try s.sessions() }).value { count = SessionRow.parse(j).count }
        }
    }
}

struct SessionRow: Identifiable, Hashable {
    let id: String, name: String, client: String, lastSeen: Date, current: Bool
    static func parse(_ json: String) -> [SessionRow] {
        guard let a = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [[String: Any]] else { return [] }
        return a.compactMap { o in
            guard let id = o["id"] as? String else { return nil }
            let raw = (o["last_seen_at"] as? Double) ?? 0
            let secs = raw > 1e11 ? raw / 1000 : raw
            let name = (o["device_name"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "Unknown device"
            return SessionRow(id: id, name: name, client: (o["client"] as? String) ?? "",
                              lastSeen: Date(timeIntervalSince1970: secs), current: (o["current"] as? Bool) ?? false)
        }.sorted { $0.current != $1.current ? $0.current : $0.lastSeen > $1.lastSeen }
    }
}

/// PI-A55 / A56: every signed-in device; tap another one to sign it out.
struct DevicesView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var rows: [SessionRow] = []
    @State private var loaded = false
    @State private var target: SessionRow?
    @State private var err: String?
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                screenTitle("Devices and sessions")
                Text("Every device signed in to your Beebeeb account.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                if !loaded { ProgressView().frame(maxWidth: .infinity).padding(.top, 40) }
                Card {
                    ForEach(Array(rows.enumerated()), id: \.element.id) { i, r in
                        if i > 0 { Divider().overlay(t.separator).padding(.leading, 54) }
                        Button { if !r.current { target = r } } label: {
                            HStack(spacing: 12) {
                                Image(systemName: icon(r.client)).frame(width: 22).foregroundStyle(t.textSecondary)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(r.name).font(.system(size: 17)).lineLimit(1)
                                    Text(r.current ? "\(r.client.isEmpty ? "Pass" : r.client) · now" : "\(r.client.isEmpty ? "Session" : r.client) · \(ago(r.lastSeen))")
                                        .font(.system(size: 13)).foregroundStyle(t.textSecondary)
                                }
                                Spacer()
                                if r.current {
                                    Text("This iPhone").font(.system(size: 12, weight: .semibold)).foregroundStyle(t.green)
                                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.green.opacity(0.15), in: Capsule())
                                } else {
                                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
                                }
                            }.padding(.horizontal, 14).frame(minHeight: 56).contentShape(Rectangle())
                        }.buttonStyle(.plain).accessibilityIdentifier("device-\(r.name)")
                    }
                }
                ErrorLine(text: err).padding(.horizontal, 16)
            }.padding(.horizontal, 16).padding(.bottom, 150)
        }
        .background(t.surface).navigationTitle("Account").navigationBarTitleDisplayMode(.inline)
        .overlay {
            if let r = target {
                ConfirmCard(title: "Sign out \(r.name)?",
                            message: "Beebeeb on that device is signed out the next time it contacts Beebeeb. Its encrypted data stays on that device until it is removed there.",
                            action: "Sign out", id: "device-confirm",
                            cancel: { target = nil },
                            confirm: {
                                target = nil
                                let s = app.session, id = r.id
                                Task {
                                    do { try await Task.detached { try s.revokeSession(id: id) }.value; await load() }
                                    catch { err = AppModel.message(error) }
                                }
                            })
            }
        }
        .animation(.easeOut(duration: 0.2), value: target)
        .task { await load() }
    }
    private func load() async {
        let s = app.session
        if let j = try? await Task.detached(operation: { try s.sessions() }).value { rows = SessionRow.parse(j) }
        loaded = true
    }
    private func icon(_ c: String) -> String {
        let l = c.lowercased()
        return l.contains("cli") || l.contains("bb") ? "terminal" : l.contains("web") ? "globe" : l.contains("desktop") || l.contains("mac") ? "laptopcomputer" : "iphone"
    }
    private func ago(_ d: Date) -> String { RelativeDateTimeFormatter().localizedString(for: d, relativeTo: Date()) }
}

/// PI-A58: what deleting the account removes.
struct DeleteInfoView: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            screenTitle("Delete your Beebeeb account")
            Text("This cannot be undone. Read carefully.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
            VStack(alignment: .leading, spacing: 4) {
                Text("Nothing can be recovered afterwards").font(.system(size: 14, weight: .semibold))
                Text("Within 30 days your encrypted data is permanently shredded. After that, not you, not us and not a court order can get it back.")
                    .font(.system(size: 13))
            }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(t.red.opacity(0.15), in: RoundedRectangle(cornerRadius: Radius.xl))
            sectionHeader("What gets deleted", t)
            Card {
                AcctRow(icon: "folder", title: "Every product's data", sub: "Drive, Pass, VPN, Chat and Mail")
                Divider().overlay(t.separator).padding(.leading, 54)
                AcctRow(icon: "link", title: "Shared links", sub: "Stop working at once")
                Divider().overlay(t.separator).padding(.leading, 54)
                AcctRow(icon: "person.2", title: "Team access", sub: "Memberships revoked")
                Divider().overlay(t.separator).padding(.leading, 54)
                AcctRow(icon: "iphone", title: "Every device", sub: "Signed out at next contact")
            }
            footnote("Audit logs are kept for 12 months (GDPR Art. 17).", t)
            Spacer()
            NavigationLink { DeleteConfirmView() } label: {
                Text("Continue").font(.system(size: 17, weight: .semibold)).foregroundStyle(.white)
                    .frame(maxWidth: .infinity).frame(height: 50)
                    .background(Color(red: 0.93, green: 0.25, blue: 0.27), in: RoundedRectangle(cornerRadius: Radius.xl))
            }.accessibilityIdentifier("delete-continue")
            Button("Cancel") { dismiss() }.font(.system(size: 17, weight: .semibold)).foregroundStyle(t.text)
                .frame(maxWidth: .infinity).accessibilityIdentifier("delete-cancel")
        }.padding(.horizontal, 16).padding(.bottom, 12)
        .background(t.surface).navigationTitle("Sign-in and devices").navigationBarTitleDisplayMode(.inline)
    }
}

/// PI-A59: type DELETE, then PI-A60 / A61: password step-up, then PI-A62.
struct DeleteConfirmView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var typed = ""
    @State private var understood = false
    @State private var password = ""
    @State private var step2 = false
    @State private var err: String?
    @State private var busy = false
    @State private var done = false
    @FocusState private var focus: Bool
    private var ready: Bool { typed == "DELETE" && understood }
    var body: some View {
        Group {
            if done { deletedView } else if step2 { passwordStep } else { typeStep }
        }
        .background(t.surface.ignoresSafeArea())
        .navigationBarBackButtonHidden(done)
    }
    private var typeStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            screenTitle("Type DELETE to confirm")
            Text("Then you will confirm it is you.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
            Text("Type DELETE").font(.system(size: 13)).foregroundStyle(t.textSecondary)
            TextField("", text: $typed).font(.system(size: 17, design: .monospaced)).textInputAutocapitalization(.characters)
                .autocorrectionDisabled().focused($focus).padding(14)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus ? t.accent : t.cardBorder, lineWidth: focus ? 1.5 : 0.5))
                .accessibilityIdentifier("delete-typed")
            Button { understood.toggle() } label: {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: understood ? "checkmark.square.fill" : "square").foregroundStyle(understood ? t.accent : t.textTertiary)
                    Text("I understand my data is encrypted and cannot be recovered after deletion.").font(.system(size: 13))
                        .foregroundStyle(t.text).multilineTextAlignment(.leading)
                }
            }.buttonStyle(.plain).accessibilityIdentifier("delete-understood")
            Spacer()
            redButton("Delete account", enabled: ready, id: "delete-account") { step2 = true; focus = false }
        }.padding(.horizontal, 16).padding(.bottom, 12).onAppear { focus = true }
    }
    private var passwordStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            screenTitle("Confirm it's you")
            Text("Enter your password to delete your account.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
            Text("Password").font(.system(size: 13)).foregroundStyle(t.textSecondary)
            HStack {
                Image(systemName: "lock").foregroundStyle(t.textTertiary)
                SecureField("", text: $password).focused($focus).accessibilityIdentifier("delete-password")
            }.padding(14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(err != nil ? t.red : (focus ? t.accent : t.cardBorder), lineWidth: 1))
            if let err { Text(err).font(.system(size: 13)).foregroundStyle(t.redText).accessibilityIdentifier("delete-error") }
            Spacer()
            redButton("Delete account", enabled: !password.isEmpty && !busy, id: "delete-confirm-password") { Task { await go() } }
        }.padding(.horizontal, 16).padding(.bottom, 12).onAppear { focus = true }
    }
    private var deletedView: some View {
        VStack(spacing: 14) {
            Spacer()
            Image(systemName: "checkmark.circle").font(.system(size: 44)).foregroundStyle(t.textSecondary)
            Text("Your account was deleted").font(.system(size: 26, weight: .bold)).accessibilityIdentifier("delete-done-title")
            Text("You're signed out on this iPhone. Within 30 days your encrypted data is permanently shredded.")
                .font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Spacer()
            PrimaryButton(title: "Done", id: "delete-done") { Task { await app.signOut() } }
        }.padding(.horizontal, 24).padding(.bottom, 12)
    }
    private func redButton(_ title: String, enabled: Bool, id: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 17, weight: .semibold)).foregroundStyle(.white)
                .frame(maxWidth: .infinity).frame(height: 50)
                .background(Color(red: 0.93, green: 0.25, blue: 0.27).opacity(enabled ? 1 : 0.45), in: RoundedRectangle(cornerRadius: Radius.xl))
        }.disabled(!enabled).accessibilityIdentifier(id)
    }
    private static func isWrongPassword(_ e: Error) -> Bool {
        if case PassFfiError.Failed(let m) = e { return m.contains("wrong_password") }
        return false
    }
    private func go() async {
        busy = true; defer { busy = false }
        let s = app.session, pw = password
        do {
            let token = try await Task.detached { try s.stepUp(password: pw) }.value
            try await Task.detached { try s.deleteAccount(confirmToken: token) }.value
            // The account is gone: drop the session and keys now, not on Done. The stage
            // stays put so the deleted screen shows; Done runs the normal sign-out.
            s.signOut()
            KeyStore().wipe()
            password = ""; err = nil; done = true
        } catch {
            password = ""
            err = Self.isWrongPassword(error) ? "That password is not right. Try again." : AppModel.message(error)
        }
    }
}

/// PI-25b: the items behind one Health row; tapping a row opens the item.
struct HealthItemsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let title: String, explain: String
    let ids: [String]
    var body: some View {
        let rows = ids.compactMap { id in app.items.first { $0.id == id } }
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                VStack(alignment: .leading, spacing: 3) {
                    Label(title, systemImage: "heart").font(.system(size: 14, weight: .semibold))
                    Text(explain).font(.system(size: 13)).foregroundStyle(t.textSecondary)
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(t.selection, in: RoundedRectangle(cornerRadius: Radius.xl))
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(t.textTertiary).padding(.top, 20).frame(maxWidth: .infinity) }
                Card {
                    ForEach(Array(rows.enumerated()), id: \.element.id) { i, r in
                        if i > 0 { Divider().overlay(t.separator).padding(.leading, 60) }
                        NavigationLink { ItemView(row: r) } label: { ItemRow(row: r) }
                            .buttonStyle(.plain).accessibilityIdentifier("health-item-\(r.item.title)")
                    }
                }
            }.padding(.horizontal, 16)
        }
        .background(t.surface).navigationTitle(title).navigationBarTitleDisplayMode(.inline)
    }
}
