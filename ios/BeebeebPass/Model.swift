import BeebeebWide
import Foundation

// JSON shapes the uniffi session returns (the item model lives in crates/beebeeb-pass/src/model.rs).

struct VaultInfo: Codable, Identifiable, Hashable {
    let id: String
    let name: String
    let icon: String?
    /// The account's role in the vault as listVaults gives it (owner, manager, editor, viewer); offline vaults list as owner.
    var role: String? = nil
    /// The vault colour key from the sealed vault meta ("vault-1".."vault-8"; empty or unknown reads as vault-1, VaultStyle).
    var color: String? = nil
    /// The vault revision listVaults gives; a rename or recolour (updateVaultMetaWithColor) sends it back.
    var revision: UInt64? = nil
}

struct ItemField: Codable, Hashable, Identifiable {
    let id: String
    let name: String
    let kind: String
    let value: String

    /// A value that is hidden on screen until its eye is on: a password, PIN, one-time code or private key.
    var isSecret: Bool { ["hidden", "pin", "otp", "ssh_private"].contains(kind) }
}

/// A named group of fields of an item (`sections`), as an import from Proton Pass, the web vault and the computer write it.
struct ItemSection: Codable, Hashable, Identifiable {
    let id: String
    let name: String
    let fields: [ItemField]
    enum CodingKeys: String, CodingKey { case id, name, fields }
    init(id: String, name: String, fields: [ItemField]) { self.id = id; self.name = name; self.fields = fields }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? ""
        fields = ((try? c.decodeIfPresent([ItemField].self, forKey: .fields)) ?? nil) ?? []
    }
}

/// One entry of `sections` that may be malformed: it decodes to nil instead of failing the whole item.
private struct LenientSection: Decodable {
    let section: ItemSection?
    init(from d: Decoder) throws { section = try? ItemSection(from: d) }
}

/// A stored passkey, public fields only (po-i16). `key` (the private key) is deliberately not a property.
struct PassPasskey: Codable, Hashable {
    let id: String
    let rpId: String
    let userName: String
    let userHandle: String      // base64url; public (the RP sets it), never logged
    let credentialId: String    // base64url
    let created: Int64
    enum CodingKeys: String, CodingKey { case id, rpId = "rp_id", userName = "user_name", userHandle = "user_handle", credentialId = "credential_id", created }
}

/// An App ID linked to a login (item key `apps`, pass-ios-app-autofill): the `.app` identifier iOS gave, exactly as given,
/// the app's display name ("" when iOS gave none) and when it was linked (unix ms). Never a website.
struct LinkedApp: Codable, Hashable {
    let id: String
    let name: String
    let added: Int64

    init(id: String, name: String, added: Int64) { self.id = id; self.name = name; self.added = added }
    enum CodingKeys: String, CodingKey { case id, name, added }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? ""
        added = (try? c.decodeIfPresent(Int64.self, forKey: .added)) ?? 0
    }
}

/// A file attached to an item (item key `attachments`, core `model::Attachment`): what the item view lists. Public fields
/// only: the file key and chunk count stay in the stored JSON and are never decoded here (core reads them to open the file).
struct PassAttachment: Codable, Hashable, Identifiable {
    let id: String
    let name: String
    let mime: String
    let size: Int64
    enum CodingKeys: String, CodingKey { case id, name, mime, size }
    init(id: String, name: String, mime: String, size: Int64) { self.id = id; self.name = name; self.mime = mime; self.size = size }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? ""
        mime = (try? c.decodeIfPresent(String.self, forKey: .mime)) ?? ""
        size = (try? c.decodeIfPresent(Int64.self, forKey: .size)) ?? 0
    }
}

/// One entry of `attachments` that may be malformed: it decodes to nil instead of failing the whole item.
private struct LenientAttachment: Decodable {
    let file: PassAttachment?
    init(from d: Decoder) throws { file = try? PassAttachment(from: d) }
}

/// One entry of `apps` that may be malformed: it decodes to nil instead of failing the whole item.
private struct LenientLinkedApp: Decodable {
    let app: LinkedApp?
    init(from d: Decoder) throws { app = try? LinkedApp(from: d) }
}

struct PassItem: Codable, Hashable {
    let type: String
    let title: String
    var fields: [ItemField] = []
    var urls: [String] = []
    var totp: String?
    var notes: String = ""
    let created: Int64
    let updated: Int64
    var trashed: Int64?
    /// Passkeys saved in this login. Public fields only: the private key in the stored record is never decoded.
    var passkeys: [PassPasskey] = []
    /// The item's favorite flag (web's ListFilter "favorites"), false when absent.
    var favorite: Bool = false
    /// The item's tags, [] when absent.
    var tags: [String] = []
    /// The App IDs linked to this login (item key `apps`), [] when absent or malformed. Never matched against a website.
    var apps: [LinkedApp] = []
    /// The item's files (pass-ios-launch 124), [] when absent; a malformed entry is left out.
    var attachments: [PassAttachment] = []
    /// The item's named groups of fields (`sections`), [] when absent; a malformed section is left out.
    var sections: [ItemSection] = []
    /// The Beebeeb Pass entry holds 12 words that this session's master key does not open. Decode only, never written.
    var lockedWords: Bool = false

    enum CodingKeys: String, CodingKey { case type, title, fields, urls, totp, notes, created, updated, trashed, passkeys, favorite, tags, apps, attachments, sections }
    /// The key entry's wire marker (crates/beebeeb-pass/src/model.rs ACCOUNT_MARK). Decode only: never written from here.
    private enum MarkKey: String, CodingKey { case bbAccount = "bb_account", bbSealed = "bb_sealed" }

    /// The type the app works with. The crate writes the Beebeeb Pass entry (ItemType::Account) on the wire as type
    /// "login" plus "bb_account": true, so older builds still read it; every check here reads "account".
    static func appType(wire: String, marked: Bool) -> String { wire == "login" && marked ? "account" : wire }
    /// The same rule on an item kept as the crate's raw JSON (the editor, the AutoFill extension).
    static func appType(raw: [String: Any]) -> String {
        appType(wire: raw["type"] as? String ?? "login", marked: (raw["bb_account"] as? Bool) == true)
    }

    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        let marked = (try? d.container(keyedBy: MarkKey.self).decodeIfPresent(Bool.self, forKey: .bbAccount)) ?? nil
        type = Self.appType(wire: try c.decode(String.self, forKey: .type), marked: marked == true)
        title = try c.decode(String.self, forKey: .title)
        fields = try c.decodeIfPresent([ItemField].self, forKey: .fields) ?? []
        urls = try c.decodeIfPresent([String].self, forKey: .urls) ?? []
        totp = try c.decodeIfPresent(String.self, forKey: .totp)
        notes = try c.decodeIfPresent(String.self, forKey: .notes) ?? ""
        created = try c.decode(Int64.self, forKey: .created)
        updated = try c.decode(Int64.self, forKey: .updated)
        trashed = try c.decodeIfPresent(Int64.self, forKey: .trashed)
        passkeys = try c.decodeIfPresent([PassPasskey].self, forKey: .passkeys) ?? []
        favorite = (try? c.decodeIfPresent(Bool.self, forKey: .favorite)) ?? false
        tags = (try? c.decodeIfPresent([String].self, forKey: .tags)) ?? []
        let linked = ((try? c.decodeIfPresent([LenientLinkedApp].self, forKey: .apps)) ?? nil) ?? []
        apps = linked.compactMap(\.app).filter { !$0.id.isEmpty }
        let files = ((try? c.decodeIfPresent([LenientAttachment].self, forKey: .attachments)) ?? nil) ?? []
        attachments = files.compactMap(\.file).filter { !$0.id.isEmpty }
        let blocks = ((try? c.decodeIfPresent([LenientSection].self, forKey: .sections)) ?? nil) ?? []
        sections = blocks.compactMap(\.section).filter { !$0.id.isEmpty }
        let sealed = ((try? d.container(keyedBy: MarkKey.self).decodeIfPresent([String].self, forKey: .bbSealed)) ?? nil) ?? []
        lockedWords = type == "account" && !sealed.isEmpty
    }

    /// The item's own fields followed by those of each section.
    var allFields: [ItemField] { fields + sections.flatMap(\.fields) }

    /// The secret of the item's first one-time code: its own, else the first field of the kind "otp", also in a section.
    var firstCode: String? {
        if let t = totp, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return t }
        return allFields.first { $0.kind == "otp" && !$0.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }?.value
    }

    /// The value of the first field with this name, compared case-insensitively ("Password" finds "password").
    func field(_ name: String) -> String? { fields.first { $0.name.caseInsensitiveCompare(name) == .orderedSame }?.value }
    /// The login's user field and password field, by the one rule (CredentialFields) every caller shares.
    var userField: ItemField? {
        CredentialFields.userIndex(names: fields.map(\.name), kinds: fields.map(\.kind)).map { fields[$0] }
    }
    var passwordField: ItemField? {
        CredentialFields.passwordIndex(names: fields.map(\.name), kinds: fields.map(\.kind), type: type).map { fields[$0] }
    }
    var username: String? { userField.flatMap { $0.value.isEmpty ? nil : $0.value } }
    /// Nil for the Beebeeb Pass entry: rows copy this without a question, and only the entry's own screen asks first.
    var password: String? { type == "account" ? nil : passwordField.flatMap { $0.value.isEmpty ? nil : $0.value } }
    /// What QuickType and the AutoFill sheet show: the username, else the title.
    var identityLabel: String { username ?? title }
    /// AutoFill candidates and password identities use exactly this.
    var isLoginBearing: Bool {
        type != "account" && (type == "login" || type == "passkey" || (urls.contains { !$0.isEmpty } && passwordField != nil))
    }
    var typeLabel: String {
        switch type {
        case "login": return "Login"
        case "note": return "Secure note"
        case "card": return "Card"
        case "api_credential": return "API credential"
        case "ssh": return "SSH key"
        case "passkey": return "Passkey"
        case "server": return "Server"
        default: return type.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

/// The web `credFields` rule (ui/src/pass/items.ts), on plain arrays so the editor can use it on raw JSON fields.
enum CredentialFields {
    private static func matches(_ name: String, _ pattern: String) -> Bool {
        name.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    /// The first field whose kind is not "hidden" or "otp" and whose name matches /user|e-?mail|login/i.
    static func userIndex(names: [String], kinds: [String]) -> Int? {
        names.indices.first { $0 < kinds.count && kinds[$0] != "hidden" && kinds[$0] != "otp" && matches(names[$0], "user|e-?mail|login") }
    }
    /// The first "hidden" field matching /pass/i; else, only for a login, the first "hidden" field.
    static func passwordIndex(names: [String], kinds: [String], type: String) -> Int? {
        let hidden = names.indices.filter { $0 < kinds.count && kinds[$0] == "hidden" }
        return hidden.first { matches(names[$0], "pass") } ?? (type == "login" ? hidden.first : nil)
    }
}

struct VaultItem: Identifiable, Hashable {
    let id: String
    let vaultId: String
    let item: PassItem
    /// The row's second line: username, or the first hidden field names for a server/API item.
    var subtitle: String {
        if let u = item.username { return u }
        if let e = item.fields.first(where: { !$0.isSecret && $0.name.caseInsensitiveCompare("email") == .orderedSame })?.value, !e.isEmpty { return e }
        if let u = item.urls.first, let h = SiteText.hostPort(u) { return h }
        return item.typeLabel
    }
    /// Anchor for the whole-vault Share sheet of a vault with no items: only its vault id is read in that mode.
    static func anchor(vault: String) -> VaultItem? {
        let j = #"{"type":"note","title":"","created":0,"updated":0}"#
        guard let it = try? JSONDecoder().decode(PassItem.self, from: Data(j.utf8)) else { return nil }
        return VaultItem(id: "anchor-" + vault, vaultId: vault, item: it)
    }
}

private struct PullReply: Decodable {
    struct Entry: Decodable { let id: String; let deleted: Bool; let item: PassItem? }
    let items: [Entry]
}

enum Decode {
    static func vaults(_ json: String) throws -> [VaultInfo] {
        try JSONDecoder().decode([VaultInfo].self, from: Data(json.utf8))
    }
    /// The first listed vault this account owns, nil when it owns none. Never a vault someone else shared: a new
    /// login or passkey saved by the extension must not land in another person's vault.
    static func ownedVault(_ json: String) throws -> VaultInfo? {
        try vaults(json).first { $0.role == "owner" }
    }
    /// The vault that opens by itself: the first one this account owns (no role: the offline vault). Somebody else's only when
    /// there is no other.
    static func firstVault(_ list: [VaultInfo]) -> VaultInfo? {
        list.first { $0.role == nil || $0.role == "owner" } ?? list.first
    }
    static func items(_ json: String, vault: String) throws -> [VaultItem] {
        try JSONDecoder().decode(PullReply.self, from: Data(json.utf8)).items.compactMap { e in
            guard !e.deleted, let it = e.item, it.trashed == nil else { return nil }
            return VaultItem(id: e.id, vaultId: vault, item: it)
        }
    }
    /// How many live items of a list this version can't read; the field is absent when there are none.
    static func unread(_ json: String) -> Int {
        (try? JSONDecoder().decode(UnreadReply.self, from: Data(json.utf8)))?.unread ?? 0
    }
    private struct UnreadReply: Decodable { let unread: Int? }
}

// MARK: history, members, shares (JSON from the uniffi history and share exports)

struct Revision: Decodable, Hashable {
    let revision: UInt64
    let createdAt: Int64
    let item: PassItem
    enum CodingKeys: String, CodingKey { case revision, createdAt = "created_at", item }
}

/// One line of the Activity tab: an item revision, with the previous one for the "what changed" text.
struct ActivityEntry: Identifiable, Hashable {
    let id: String
    let itemId: String
    let title: String
    let kind: String     // created | edited
    let detail: String
    let at: Int64        // ms
}

struct VaultMember: Decodable, Hashable, Identifiable {
    let userId: String
    let email: String
    let role: String
    var id: String { userId }
    enum CodingKeys: String, CodingKey { case userId = "user_id", email, role }
}

struct SharedItemRow: Decodable, Hashable, Identifiable {
    let shareId: String
    let vaultId: String
    let itemId: String
    let role: String
    let fromEmail: String
    /// Unix seconds the item was shared; 0 means no date.
    let createdAt: Int64
    var id: String { shareId }
    enum CodingKeys: String, CodingKey { case shareId = "share_id", vaultId = "vault_id", itemId = "item_id", role, fromEmail = "from_email", createdAt = "created_at" }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        shareId = try c.decode(String.self, forKey: .shareId)
        vaultId = try c.decode(String.self, forKey: .vaultId)
        itemId = try c.decode(String.self, forKey: .itemId)
        role = try c.decode(String.self, forKey: .role)
        fromEmail = try c.decodeIfPresent(String.self, forKey: .fromEmail) ?? ""
        createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
    }
}

/// A vault another account shared with this one (uniffi `sharedVaults()`).
struct SharedVaultRow: Decodable, Hashable, Identifiable {
    let vaultId: String
    let name: String
    let role: String
    let fromEmail: String
    /// Unix seconds this account joined the vault (parsed from ISO 8601); 0 means no date.
    let joinedAt: Int64
    var id: String { vaultId }
    enum CodingKeys: String, CodingKey { case vaultId = "vault_id", name, role, fromEmail = "from_email", joinedAt = "joined_at" }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        vaultId = try c.decode(String.self, forKey: .vaultId)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        role = try c.decodeIfPresent(String.self, forKey: .role) ?? "viewer"
        fromEmail = try c.decodeIfPresent(String.self, forKey: .fromEmail) ?? ""
        // The crate sends ISO 8601 UTC text ("2026-11-24T13:26:24Z"); a Unix number is accepted too.
        if let n = try? c.decodeIfPresent(Int64.self, forKey: .joinedAt) { joinedAt = n }
        else if let t = try? c.decodeIfPresent(String.self, forKey: .joinedAt), let d = ISO8601DateFormatter().date(from: t) { joinedAt = Int64(d.timeIntervalSince1970) }
        else { joinedAt = 0 }
    }
}

struct SharedOpened: Decodable { let id: String; let item: PassItem }

extension Decode {
    static func revisions(_ json: String) throws -> [Revision] { try JSONDecoder().decode([Revision].self, from: Data(json.utf8)) }
    static func members(_ json: String) throws -> [VaultMember] { try JSONDecoder().decode([VaultMember].self, from: Data(json.utf8)) }
    static func shared(_ json: String) throws -> [SharedItemRow] { try JSONDecoder().decode([SharedItemRow].self, from: Data(json.utf8)) }
    static func sharedVaults(_ json: String) throws -> [SharedVaultRow] { try JSONDecoder().decode([SharedVaultRow].self, from: Data(json.utf8)) }
    static func sharedOpened(_ json: String) throws -> SharedOpened { try JSONDecoder().decode(SharedOpened.self, from: Data(json.utf8)) }
}

// MARK: whole-vault invites (uniffi `invites()` and `vaultInvites(vaultId)`)

/// One invite as core returns it. The invitee's list fills `inviterEmail`/`inviterId`; the owner's list of a vault fills `inviteeId` only.
struct InviteRow: Decodable, Hashable, Identifiable {
    let id: String
    let vaultId: String
    let vaultName: String?
    let role: String
    let inviterEmail: String
    /// pending | accepted | ready | (a server may also say expired, declined, cancelled)
    let status: String
    let inviterId: String
    let inviteeId: String
    let acceptedHere: Bool
    let createdAt: String
    enum CodingKeys: String, CodingKey {
        case id, vaultId = "vault_id", vaultName = "vault_name", role, inviterEmail = "inviter_email", status
        case inviterId = "inviter_id", inviteeId = "invitee_id", acceptedHere = "accepted_here", createdAt = "created_at"
    }
    init(id: String, vaultId: String, vaultName: String? = nil, role: String = "editor", inviterEmail: String = "", status: String,
         inviterId: String = "", inviteeId: String = "", acceptedHere: Bool = false, createdAt: String = "") {
        self.id = id; self.vaultId = vaultId; self.vaultName = vaultName; self.role = role; self.inviterEmail = inviterEmail
        self.status = status; self.inviterId = inviterId; self.inviteeId = inviteeId; self.acceptedHere = acceptedHere; self.createdAt = createdAt
    }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        vaultId = try c.decode(String.self, forKey: .vaultId)
        vaultName = try c.decodeIfPresent(String.self, forKey: .vaultName)
        role = try c.decodeIfPresent(String.self, forKey: .role) ?? "viewer"
        inviterEmail = try c.decodeIfPresent(String.self, forKey: .inviterEmail) ?? ""
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "pending"
        inviterId = try c.decodeIfPresent(String.self, forKey: .inviterId) ?? ""
        inviteeId = try c.decodeIfPresent(String.self, forKey: .inviteeId) ?? ""
        acceptedHere = try c.decodeIfPresent(Bool.self, forKey: .acceptedHere) ?? false
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
    }
    /// Unix seconds the invite was created; 0 for none.
    var created: Int64 { ISO8601DateFormatter().date(from: createdAt).map { Int64($0.timeIntervalSince1970) } ?? 0 }
}

/// Where an invite stands. One mapping for both sides, kept pure so a DEBUG check can run it.
enum InviteStage: String {
    case invited      // recipient: not accepted yet (owner: waiting to accept)
    case accepted     // accepted, waiting for the owner's approve (owner: compare and approve)
    case ready        // approved: the recipient finishes (opens the vault)
    case expired
    case declined     // recipient declined (owner view) or the owner cancelled (recipient view)
}

enum InviteMap {
    static func stage(_ r: InviteRow) -> InviteStage {
        switch r.status.lowercased() {
        case "accepted": return .accepted
        case "ready", "approved": return .ready
        case "expired": return .expired
        case "declined", "rejected", "cancelled", "canceled": return .declined
        default: return .invited
        }
    }

    /// Recipient: invites shown in the Invitations list (accepted ones show as waiting rows, same list).
    /// An approved invite whose finish failed stays listed (its row carries the calm message), so it never vanishes.
    /// So does an approved invite this device has no accept record for (`stuck`): it can only be declined here.
    static func recipientList(_ rows: [InviteRow], finishFailed: Set<String> = []) -> [InviteRow] {
        rows.filter { stage($0) != .ready || stuck($0) || finishFailed.contains($0.id) }
    }

    /// Approved, but accepted on another device or before a sign-out: core refuses to finish it here (no accept record).
    static func stuck(_ r: InviteRow) -> Bool { stage(r) == .ready && !r.acceptedHere }

    /// Recipient: approved invites this device accepted, to finish now (not those that already failed once: no silent retry).
    static func toFinish(_ rows: [InviteRow], skipping failed: Set<String> = []) -> [InviteRow] {
        rows.filter { stage($0) == .ready && $0.acceptedHere && !failed.contains($0.id) }
    }

    /// Row title: the vault name once finished; before that the name is encrypted under the vault key, so the row names the sender.
    static func rowTitle(_ r: InviteRow, sender: String) -> String { r.vaultName ?? String(localized: "Shared vault from \(sender)", comment: "Invitation row title when the vault name is still sealed; the sender's address") }
    /// Row second line; without a name the title already names the sender and the role pill says the role.
    static func rowSub(_ r: InviteRow, sender: String) -> String {
        [r.vaultName == nil ? nil : sender, shortDate(r.created)].compactMap { $0 }.joined(separator: " · ")
    }

    /// Calm text for a failed finish; nil when the error is not one of the two that need the person.
    static func finishFailure(_ raw: String, sender: String) -> (title: String, text: String)? {
        if raw.contains("invite_not_accepted") {
            return (String(localized: "This invite wasn't accepted on this \(BBDevice.word)", comment: "Finish failed: title"),
                    String(localized: "Accept it here first. If you accepted it on another device, finish it there.", comment: "Finish failed: what to do"))
        }
        if raw.contains("peer_key_changed") {
            return (String(localized: "\(sender)'s key changed", comment: "Finish failed: title; the sender's address"),
                    String(localized: "Nothing was shared. Ask them to invite you again, and compare the safety number with them before you accept.", comment: "Finish failed: what to do"))
        }
        return nil
    }

    /// Recipient: rows this device accepted that were waiting and are now gone while their vault never arrived: the owner cancelled.
    static func cancelled(before: [String: InviteRow], now: [InviteRow], vaultIds: Set<String>) -> [InviteRow] {
        let ids = Set(now.map(\.id))
        return before.values.filter { !ids.contains($0.id) && !vaultIds.contains($0.vaultId) }.sorted { $0.id < $1.id }
    }

    /// Owner: invites this device saw open that are gone now while the invitee never joined: declined (or cancelled, expired).
    static func gone(before: [String: InviteRow], now: [InviteRow], memberIds: Set<String>) -> [InviteRow] {
        let ids = Set(now.map(\.id))
        return before.values.filter { !ids.contains($0.id) && !($0.inviteeId.isEmpty ? false : memberIds.contains($0.inviteeId)) }.sorted { $0.id < $1.id }
    }

    /// "Can view", "Can edit" or "Can manage" for a member's or an invite's role.
    static func roleWord(_ role: String) -> String {
        switch role {
        case "viewer": return String(localized: "Can view", comment: "Role: may open the items")
        case "manager": return String(localized: "Can manage", comment: "Role: may change the items and let people in")
        default: return String(localized: "Can edit", comment: "Role: may open and change the items")
        }
    }

    /// "22 Nov" for a Unix-seconds date; nil for none.
    static func shortDate(_ unix: Int64) -> String? {
        guard unix > 0 else { return nil }
        let f = DateFormatter(); f.locale = Locale.current
        f.setLocalizedDateFormatFromTemplate("dMMM")   // "22 Nov" in English (UK order), the user's order elsewhere
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(unix)))
    }
}

struct SafetyInfo: Decodable { let digits: String; let keyFp: String; enum CodingKeys: String, CodingKey { case digits, keyFp = "key_fp" } }

extension Decode {
    static func invites(_ json: String) throws -> [InviteRow] { try JSONDecoder().decode([InviteRow].self, from: Data(json.utf8)) }
    static func safety(_ json: String) throws -> SafetyInfo { try JSONDecoder().decode(SafetyInfo.self, from: Data(json.utf8)) }
}

/// Saves and loads core's sealed peer pins around closures, so a DEBUG check can run it without a session.
enum PeerPersist {
    /// Saves the blob only when core says the pins changed; clears the dirty mark only after the write. Returns whether it saved.
    @discardableResult
    static func save(dirty: () -> Bool, blob: () throws -> String, write: (String) -> Void, saved: () -> Void) -> Bool {
        guard dirty(), let b = try? blob() else { return false }
        write(b); saved()
        return true
    }
    /// Loads a saved blob (nil or damaged: the store stays empty, nothing is thrown at the person).
    @discardableResult
    static func load(blob: String?, into load: (String) throws -> Void) -> Bool {
        guard let blob, !blob.isEmpty else { return false }
        return (try? load(blob)) != nil
    }
}

/// A website as text (shared with the AutoFill extension, which has no VaultIndex).
enum SiteText {
    /// "https://www.Airbnb.nl:8443/login?x=1" to "airbnb.nl:8443": host and port, no scheme, `www.`, path, query or fragment.
    nonisolated static func hostPort(_ url: String) -> String? {
        let h = split(url).0
        return h.isEmpty ? nil : h
    }

    /// A website split into host[:port] (lowercase, no `www.`) and the rest (path, query, fragment).
    nonisolated static func split(_ url: String) -> (String, String) {
        var s = url.trimmingCharacters(in: .whitespacesAndNewlines)
        if let r = s.range(of: "://") { s = String(s[r.upperBound...]) }
        let end = s.firstIndex { $0 == "/" || $0 == "?" || $0 == "#" } ?? s.endIndex
        var host = String(s[..<end]).lowercased()
        if let at = host.lastIndex(of: "@") { host = String(host[host.index(after: at)...]) }
        if host.hasPrefix("www.") { host.removeFirst(4) }
        return (host, String(s[end...]))
    }
}
