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
