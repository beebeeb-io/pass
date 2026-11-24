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

    enum CodingKeys: String, CodingKey { case type, title, fields, urls, totp, notes, created, updated, trashed }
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
