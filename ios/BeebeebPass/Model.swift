import Foundation

// JSON shapes the uniffi session returns (the item model lives in crates/beebeeb-pass/src/model.rs).

struct VaultInfo: Codable, Identifiable, Hashable {
    let id: String
    let name: String
    let icon: String?
}

struct ItemField: Codable, Hashable, Identifiable {
    let id: String
    let name: String
    let kind: String
    let value: String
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

    enum CodingKeys: String, CodingKey { case type, title, fields, urls, totp, notes, created, updated, trashed, passkeys }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        type = try c.decode(String.self, forKey: .type)
        title = try c.decode(String.self, forKey: .title)
        fields = try c.decodeIfPresent([ItemField].self, forKey: .fields) ?? []
        urls = try c.decodeIfPresent([String].self, forKey: .urls) ?? []
        totp = try c.decodeIfPresent(String.self, forKey: .totp)
        notes = try c.decodeIfPresent(String.self, forKey: .notes) ?? ""
        created = try c.decode(Int64.self, forKey: .created)
        updated = try c.decode(Int64.self, forKey: .updated)
        trashed = try c.decodeIfPresent(Int64.self, forKey: .trashed)
        passkeys = try c.decodeIfPresent([PassPasskey].self, forKey: .passkeys) ?? []
    }

    func field(_ name: String) -> String? { fields.first { $0.name == name }?.value }
    var username: String? { field("username") }
    var password: String? { field("password") }
    var typeLabel: String {
        switch type {
        case "login": return "Login"
        case "note": return "Secure note"
        case "card": return "Card"
        case "api_credential": return "API credential"
        case "ssh": return "SSH key"
        default: return type.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

struct VaultItem: Identifiable, Hashable {
    let id: String
    let vaultId: String
    let item: PassItem
    /// The row's second line: username, or the first hidden field names for a server/API item.
    var subtitle: String { item.username ?? item.field("email") ?? item.urls.first ?? item.typeLabel }
}

private struct PullReply: Decodable {
    struct Entry: Decodable { let id: String; let deleted: Bool; let item: PassItem? }
    let items: [Entry]
}

enum Decode {
    static func vaults(_ json: String) throws -> [VaultInfo] {
        try JSONDecoder().decode([VaultInfo].self, from: Data(json.utf8))
    }
    static func items(_ json: String, vault: String) throws -> [VaultItem] {
        try JSONDecoder().decode(PullReply.self, from: Data(json.utf8)).items.compactMap { e in
            guard !e.deleted, let it = e.item, it.trashed == nil else { return nil }
            return VaultItem(id: e.id, vaultId: vault, item: it)
        }
    }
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
    var id: String { shareId }
    enum CodingKeys: String, CodingKey { case shareId = "share_id", vaultId = "vault_id", itemId = "item_id", role, fromEmail = "from_email" }
}

struct SharedOpened: Decodable { let id: String; let item: PassItem }

extension Decode {
    static func revisions(_ json: String) throws -> [Revision] { try JSONDecoder().decode([Revision].self, from: Data(json.utf8)) }
    static func members(_ json: String) throws -> [VaultMember] { try JSONDecoder().decode([VaultMember].self, from: Data(json.utf8)) }
    static func shared(_ json: String) throws -> [SharedItemRow] { try JSONDecoder().decode([SharedItemRow].self, from: Data(json.utf8)) }
    static func sharedOpened(_ json: String) throws -> SharedOpened { try JSONDecoder().decode(SharedOpened.self, from: Data(json.utf8)) }
}
