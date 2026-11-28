import SwiftUI

/// List row content for the account screens: icon, title, optional second line and trailing value. The system
/// List draws the chevron of a NavigationLink and the row separators.
private struct AcctRow: View {
    @Environment(\.theme) private var t
    let icon: String, title: String
    var sub: String?, value: String?, red = false, tile = false
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 30
    var body: some View {
        HStack(spacing: 12) {
            if tile {
                Image(systemName: icon).font(.subheadline).foregroundStyle(t.textSecondary)
                    .frame(width: side, height: side).background(t.tile, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            } else {
                Image(systemName: icon).frame(width: 22).foregroundStyle(red ? t.redText : t.textSecondary)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).foregroundStyle(red ? t.redText : t.text)
                if let sub { Text(sub).font(.footnote).foregroundStyle(t.textSecondary) }
            }
            Spacer()
            if let value { Text(value).foregroundStyle(t.textSecondary) }
        }.frame(minHeight: 44)
    }
}

/// Section header as the frames draw it: small capitals.
private func head(_ title: String) -> some View { Text(title).font(.footnote).textCase(.uppercase) }

private extension View {
    /// Inset-grouped list on the app surface, rows on the card colour.
    func accountList(_ t: Theme) -> some View {
        self.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(t.bg)
    }
}

/// PI-A51: the account profile and the products it signs in to.
struct AccountView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var body: some View {
        List {
            Section {
                HStack(spacing: 12) {
                    Text(String(app.email.prefix(2)).uppercased()).font(.title3.weight(.semibold))
                        .frame(width: 56, height: 56).background(t.tile, in: Circle())
                    VStack(alignment: .leading, spacing: 3) {
                        Text(app.email).font(.subheadline.monospaced()).lineLimit(1).minimumScaleFactor(0.7)
                            .accessibilityIdentifier("account-email")
                    }
                }.padding(.vertical, 4).listRowBackground(t.card)
            }
            Section {
                AcctRow(icon: "key", title: "Recovery phrase", sub: "Shown once at sign-up", tile: true).listRowBackground(t.card)
            } header: { head("Recovery") } footer: {
                Text("We can't show it again. Keep your 12 words on paper or in a password manager.")
            }
            Section {
                HStack(spacing: 12) {
                    AcctRow(icon: "key", title: "Pass", tile: true)
                    Text("This app").font(.caption.weight(.semibold)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                }.frame(minHeight: 44).listRowBackground(t.card)
            } header: { head("This account uses") } footer: {
                Text("State on this iPhone. One account and one phrase for every product; each keeps its own encryption keys.")
            }
            Section {
                NavigationLink { SecurityView() } label: { AcctRow(icon: "lock.shield", title: "Sign-in and devices") }
                    .accessibilityIdentifier("account-security").listRowBackground(t.card)
            } header: { head("Pass") }
        }
        .accountList(t).navigationTitle("Account").navigationBarTitleDisplayMode(.large)
    }
}

/// PI-A52 / A57 / A57a: sign-in and devices, sign out, delete.
struct SecurityView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var count: Int?
    @State private var confirm: Confirm?
    @State private var err: String?
    enum Confirm: Identifiable { case pass, all; var id: Self { self } }
    var body: some View {
        List {
            Section {
                NavigationLink { DevicesView() } label: {
                    AcctRow(icon: "iphone", title: "Devices and sessions", value: count.map(String.init))
                }.accessibilityIdentifier("security-devices").listRowBackground(t.card)
            } header: { head("Devices") }
            Section {
                Button { confirm = .pass } label: { AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of Pass", red: true) }
                    .accessibilityIdentifier("security-sign-out").listRowBackground(t.card)
                Button { confirm = .all } label: {
                    AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of all Beebeeb apps", sub: "On this iPhone", red: true)
                }.accessibilityIdentifier("security-sign-out-all").listRowBackground(t.card)
            } header: { head("Sign out") } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Signing out of Pass signs out Pass on this iPhone only. The other Beebeeb apps stay signed in.")
                    ErrorLine(text: err)
                }
            }
            Section {
                NavigationLink { DeleteInfoView() } label: { AcctRow(icon: "trash", title: "Delete your Beebeeb account", red: true) }
                    .accessibilityIdentifier("security-delete").listRowBackground(t.card)
            } header: { head("Delete") } footer: {
                Text("Permanently destroys your encryption keys and all data. This cannot be undone.")
            }
        }
        .accountList(t).navigationTitle("Sign-in and devices").navigationBarTitleDisplayMode(.large)
        .alert(
            confirm == .all ? "Sign out of all Beebeeb apps on this iPhone?" : "Sign out of Pass?",
            isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } }), presenting: confirm
        ) { c in
            Button(c == .all ? "Sign out of all" : "Sign out", role: .destructive) {
                Task {
                    if c == .all {
                        let s = app.session
                        do { try await Task.detached { try s.revokeAll() }.value }
                        catch { err = AppModel.message(error); return }
                    }
                    await app.signOut()
                }
            }.accessibilityIdentifier("security-confirm-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("security-confirm-cancel")
        } message: { c in
            Text(c == .pass
                 ? "This signs out Pass on this iPhone only. Drive, VPN, Chat and Mail stay signed in. Your data stays encrypted on this iPhone; signing in again opens it."
                 : "Drive, Pass, VPN, Chat and Mail on this iPhone are signed out. Their data stays encrypted on this iPhone; signing in again opens it. Your other devices stay signed in.")
        }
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
    @State private var others = false
    @State private var err: String?
    var body: some View {
        List {
            Section {
                if !loaded { ProgressView().frame(maxWidth: .infinity).listRowBackground(t.card) }
                ForEach(rows) { r in
                    Button { if !r.current { target = r } } label: {
                        HStack(spacing: 12) {
                            Image(systemName: icon(r.client)).frame(width: 22).foregroundStyle(t.textSecondary)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(r.name).lineLimit(1).foregroundStyle(t.text)
                                Text("\(kind(r.client)) · \(r.current ? "now" : ago(r.lastSeen))")
                                    .font(.footnote).foregroundStyle(t.textSecondary)
                            }
                            Spacer()
                            if r.current {
                                HStack(spacing: 5) {
                                    Circle().fill(t.green).frame(width: 6, height: 6)
                                    Text("This iPhone")
                                }.font(.caption.weight(.semibold)).foregroundStyle(t.green)
                                    .padding(.horizontal, 8).padding(.vertical, 4).background(t.green.opacity(0.15), in: Capsule())
                            } else {
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
                            }
                        }.frame(minHeight: 48)
                    }.accessibilityIdentifier("device-\(r.name)").listRowBackground(t.card)
                }
            } header: { Text("Every device that is signed in to your account.").font(.subheadline).foregroundStyle(t.textSecondary).textCase(nil) } footer: { ErrorLine(text: err) }
        }
        .accountList(t).navigationTitle("Devices and sessions").navigationBarTitleDisplayMode(.large)
        .safeAreaInset(edge: .bottom) {
            if rows.contains(where: { !$0.current }) {
                GlassButton(title: "Sign out everywhere else", id: "devices-sign-out-others") { others = true }.tint(t.text)
                    .padding(.horizontal, 16).padding(.bottom, 8)
            }
        }
        .alert("Sign out everywhere else?", isPresented: $others) {
            Button("Sign out", role: .destructive) {
                let s = app.session
                Task {
                    do { try await Task.detached { try s.revokeOthers() }.value; await load() }
                    catch { err = AppModel.message(error) }
                }
            }.accessibilityIdentifier("devices-others-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("devices-others-cancel")
        } message: {
            Text("Every other device is signed out the next time it contacts Beebeeb.")
        }
        .alert(
            target.map { "Sign out \($0.name)?" } ?? "",
            isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }), presenting: target
        ) { r in
            Button("Sign out", role: .destructive) {
                let s = app.session, id = r.id
                Task {
                    do { try await Task.detached { try s.revokeSession(id: id) }.value; await load() }
                    catch { err = AppModel.message(error) }
                }
            }.accessibilityIdentifier("device-confirm-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("device-confirm-cancel")
        } message: { _ in
            Text("Beebeeb on that device is signed out the next time it contacts Beebeeb. Its encrypted data stays on that device until it is removed there.")
        }
        .task { await load() }
    }
    private func load() async {
        let s = app.session
        if let j = try? await Task.detached(operation: { try s.sessions() }).value { rows = SessionRow.parse(j) }
        loaded = true
    }
    /// The client the session reports, in words.
    private func kind(_ c: String) -> String {
        switch c.lowercased() {
        case "": return "Session"
        case "ios": return "iOS app"
        case "android": return "Android app"
        case "web": return "Web"
        case "cli": return "Command line"
        case "desktop": return "Desktop app"
        default: return c
        }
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
        List {
            Section {
                VStack(alignment: .leading, spacing: 4) {
                    Label("Nothing can be recovered afterwards", systemImage: "exclamationmark.circle").font(.subheadline.weight(.semibold))
                        .foregroundStyle(t.redText)
                    Text("Within 30 days your encrypted data is permanently shredded. After that, not you, not us and not a court order can get it back.")
                        .font(.footnote).foregroundStyle(t.text)
                }.padding(.vertical, 4).listRowBackground(t.red.opacity(0.15))
            } header: { Text("This cannot be undone. Read carefully.").textCase(nil).font(.subheadline) }
            Section {
                AcctRow(icon: "folder", title: "Every product's data", sub: "Drive, Pass, VPN, Chat and Mail").listRowBackground(t.card)
                AcctRow(icon: "link", title: "Shared links", sub: "Stop working at once").listRowBackground(t.card)
                AcctRow(icon: "person.2", title: "Team access", sub: "Memberships revoked").listRowBackground(t.card)
                AcctRow(icon: "iphone", title: "Every device", sub: "Signed out at next contact").listRowBackground(t.card)
            } header: { Text("What gets deleted") } footer: { Text("Audit logs are kept for 12 months (GDPR Art. 17).") }
        }
        .accountList(t).navigationTitle("Delete your Beebeeb account").navigationBarTitleDisplayMode(.large)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 8) {
                NavigationLink { DeleteConfirmView() } label: {
                    Text("Continue").font(.headline).frame(maxWidth: .infinity)
                }.buttonStyle(.glassProminent).controlSize(.large).tint(t.red).accessibilityIdentifier("delete-continue")
                GlassButton(title: "Cancel", id: "delete-cancel") { dismiss() }
            }.padding(.horizontal, 16).padding(.bottom, 8)
        }
    }
}

/// PI-A59: type DELETE (a Form field), then the password step-up on the next pushed screen.
struct DeleteConfirmView: View {
    @Environment(\.theme) private var t
    @State private var typed = ""
    @State private var understood = false
    @State private var step2 = false
    @FocusState private var focus: Bool
    private var ready: Bool { typed == "DELETE" && understood }
    var body: some View {
        Form {
            Section {
                TextField("", text: $typed).font(.bbMono).textInputAutocapitalization(.characters)
                    .autocorrectionDisabled().focused($focus).accessibilityIdentifier("delete-typed")
                    .listRowBackground(t.card)
            } header: { Text("Type DELETE") } footer: { Text("Then you will confirm it is you.") }
            Section {
                Toggle("I understand my data is encrypted and cannot be recovered after deletion.", isOn: $understood)
                    .font(.footnote).tint(t.accent).accessibilityIdentifier("delete-understood").listRowBackground(t.card)
            }
        }
        .scrollContentBackground(.hidden).background(t.surface)
        .navigationTitle("Type DELETE to confirm").navigationBarTitleDisplayMode(.large)
        .navigationDestination(isPresented: $step2) { DeletePasswordView() }
        .safeAreaInset(edge: .bottom) {
            Button { focus = false; step2 = true } label: { Text("Delete account").font(.headline).frame(maxWidth: .infinity) }
                .buttonStyle(.glassProminent).controlSize(.large).tint(t.red).disabled(!ready)
                .accessibilityIdentifier("delete-account").padding(.horizontal, 16).padding(.bottom, 8)
        }
        .onAppear { focus = true }
    }
}

/// PI-A60 / A61: password step-up (a Form field), then PI-A62 once the account is gone.
struct DeletePasswordView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var password = ""
    @State private var err: String?
    @State private var busy = false
    @State private var done = false
    @FocusState private var focus: Bool
    var body: some View {
        Group { if done { deletedView } else { passwordStep } }
            .background(t.surface.ignoresSafeArea())
            .navigationBarBackButtonHidden(done)
    }
    private var passwordStep: some View {
        Form {
            Section {
                HStack {
                    Image(systemName: "lock").foregroundStyle(t.textTertiary)
                    SecureField("", text: $password).focused($focus).accessibilityIdentifier("delete-password")
                }.listRowBackground(t.card)
            } header: { Text("Password") } footer: {
                if let err { Text(err).foregroundStyle(t.redText).accessibilityIdentifier("delete-error") }
                else { Text("Enter your password to delete your account.") }
            }
        }
        .scrollContentBackground(.hidden).background(t.surface)
        .navigationTitle("Confirm it's you").navigationBarTitleDisplayMode(.large)
        .safeAreaInset(edge: .bottom) {
            Button { Task { await go() } } label: { Text("Delete account").font(.headline).frame(maxWidth: .infinity) }
                .buttonStyle(.glassProminent).controlSize(.large).tint(t.red).disabled(password.isEmpty || busy)
                .accessibilityIdentifier("delete-confirm-password").padding(.horizontal, 16).padding(.bottom, 8)
        }
        .onAppear { focus = true }
    }
    private var deletedView: some View {
        VStack(spacing: 14) {
            Spacer()
            Image(systemName: "checkmark.circle").font(.largeTitle).imageScale(.large).foregroundStyle(t.textSecondary)
            Text("Your account was deleted").font(.title.bold()).multilineTextAlignment(.center).accessibilityIdentifier("delete-done-title")
            Text("You're signed out on this iPhone. Within 30 days your encrypted data is permanently shredded.")
                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Spacer()
            PrimaryButton(title: "Done", id: "delete-done") { Task { await app.signOut() } }
        }.padding(.horizontal, 24).padding(.bottom, 12)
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
        List {
            Section {
                VStack(alignment: .leading, spacing: 3) {
                    Label(title, systemImage: "heart").font(.subheadline.weight(.semibold))
                    Text(explain).font(.footnote).foregroundStyle(t.textSecondary)
                }.padding(.vertical, 4).listRowBackground(t.selection)
            }
            Section {
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(t.textTertiary).frame(maxWidth: .infinity).listRowBackground(t.card) }
                ForEach(rows, id: \.id) { r in
                    NavigationLink { ItemView(row: r) } label: { ItemRow(row: r) }
                        .accessibilityIdentifier("health-item-\(r.item.title)").listRowBackground(t.card)
                }
            }
        }
        .accountList(t).navigationTitle(title).navigationBarTitleDisplayMode(.inline)
    }
}
