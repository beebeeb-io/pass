import Foundation

// Shared site matching and login usage (task 57). Compiled into the app and the AutoFill extension.
// Foundation has no public-suffix API (checked in the iOS 26 SDK), so the multi-label suffixes are embedded below.

/// A page or app asking for a login: host plus path (empty for a domain identifier).
struct SitePage: Equatable {
    var host: String
    var path: String
    var label: String { host + path }
}

enum SiteMatch: Equatable {
    case page(specificity: Int)
    case site
}

enum Site {
    /// "https://www.Crm.Northwind.studio/x?y#z" or "crm.northwind.studio" to the lowercase host without `www.`.
    nonisolated static func host(of s: String) -> String? {
        parts(of: s)?.host
    }

    /// URL identifiers keep their path (no query, fragment or trailing slash); a bare domain has an empty path.
    nonisolated static func page(of identifier: String) -> SitePage? {
        guard let p = parts(of: identifier) else { return nil }
        return SitePage(host: p.host, path: p.path)
    }

    nonisolated private static func parts(of s: String) -> (host: String, path: String)? {
        // Scheme and host are case-insensitive; the path is not ("/Orgs/X" and "/orgs/x" can be two pages).
        let raw = s.trimmingCharacters(in: .whitespaces)
        guard !raw.isEmpty else { return nil }
        let withScheme = raw.contains("://") ? raw : "https://" + raw
        guard let c = URLComponents(string: withScheme), var h = c.host?.lowercased(), !h.isEmpty else { return nil }
        if h.hasPrefix("www.") { h.removeFirst(4) }
        var path = c.path
        while path.hasSuffix("/") { path.removeLast() }
        return (h, path)
    }

    nonisolated private static func isIP(_ h: String) -> Bool {
        if h.contains(":") { return true }
        let p = h.split(separator: ".", omittingEmptySubsequences: false)
        return p.count == 4 && p.allSatisfy { !$0.isEmpty && $0.allSatisfy(\.isASCII) && $0.allSatisfy(\.isNumber) }
    }

    /// Multi-label public suffixes (no network, no download). Any single label is a suffix by itself.
    nonisolated private static let suffixes: Set<String> = [
        "co.uk", "org.uk", "me.uk", "ltd.uk", "plc.uk", "ac.uk", "gov.uk", "net.uk", "sch.uk",
        "com.au", "net.au", "org.au", "edu.au", "gov.au", "id.au", "co.nz", "org.nz", "net.nz", "govt.nz", "ac.nz",
        "co.jp", "or.jp", "ne.jp", "ac.jp", "go.jp", "co.kr", "or.kr", "co.in", "net.in", "org.in", "gen.in",
        "com.br", "net.br", "org.br", "gov.br", "com.ar", "com.mx", "com.co", "com.pe", "com.ve", "com.uy",
        "co.za", "org.za", "com.cn", "net.cn", "org.cn", "gov.cn", "com.hk", "org.hk", "com.tw", "org.tw",
        "com.sg", "com.my", "com.ph", "co.th", "co.id", "com.vn", "com.tr", "com.ua", "com.pl", "com.ru",
        "co.il", "org.il", "com.eg", "com.ng", "co.ke", "com.sa", "com.pk", "com.bd", "co.at", "or.at", "com.de",
        "github.io", "gitlab.io", "netlify.app", "vercel.app", "pages.dev", "workers.dev", "herokuapp.com",
        "azurewebsites.net", "azurestaticapps.net", "blogspot.com", "blogspot.nl", "blogspot.co.uk", "appspot.com",
        "cloudfront.net", "s3.amazonaws.com", "amazonaws.com", "elasticbeanstalk.com", "web.app", "firebaseapp.com",
        "onrender.com", "fly.dev", "surge.sh", "glitch.me", "repl.co", "now.sh", "netlify.com", "github.dev",
        "wordpress.com", "weebly.com", "wixsite.com", "myshopify.com", "square.site", "webflow.io", "framer.app",
        "ngrok.io", "ngrok.app", "trycloudflare.com", "railway.app", "deno.dev", "streamlit.app", "gitbook.io",
        "vercel.dev", "azureedge.net", "cloudapp.azure.com", "ondigitalocean.app", "supabase.co", "workers.dev",
    ]

    /// The public suffix of the host's labels, as an index into them (0 means the host is itself a suffix).
    nonisolated private static func suffixStart(_ labels: [Substring]) -> Int {
        for i in 0..<labels.count where suffixes.contains(labels[i...].joined(separator: ".")) { return i }
        return max(labels.count - 1, 0)
    }

    /// eTLD+1, or nil for an IP, a single-label host (localhost) and a host that is itself a public suffix.
    nonisolated static func registrableDomain(_ host: String) -> String? {
        let h = host.lowercased()
        guard !h.isEmpty, !isIP(h) else { return nil }
        let labels = h.split(separator: ".", omittingEmptySubsequences: false)
        guard labels.count >= 2, labels.allSatisfy({ !$0.isEmpty }) else { return nil }
        let i = suffixStart(labels)
        return i == 0 ? nil : labels[(i - 1)...].joined(separator: ".")
    }

    nonisolated private static func isPublicSuffix(_ host: String) -> Bool {
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        return labels.count >= 2 && !isIP(host) && suffixes.contains(host)
    }

    nonisolated private static func segments(_ path: String) -> Int { path.split(separator: "/").count }

    /// `.page`: same host and the saved path a prefix of the page's path on a segment boundary (any saved path when
    /// the page has none). `.site`: same registrable domain otherwise. nil: no match.
    nonisolated static func match(saved url: String, page: SitePage) -> SiteMatch? {
        guard !page.host.isEmpty, let s = parts(of: url), !isPublicSuffix(s.host) else { return nil }
        if s.host == page.host {
            if page.path.isEmpty || s.path.isEmpty || page.path == s.path || page.path.hasPrefix(s.path + "/") {
                return .page(specificity: segments(s.path))
            }
            return isPublicSuffix(page.host) ? nil : .site
        }
        if let a = registrableDomain(s.host), a == registrableDomain(page.host) { return .site }
        return nil
    }
}

// MARK: usage

/// Last use per item per key (the host, and host + path), one per vault. Sealed by core as the JSON of a `note` item
/// with one extra key; the file is simple on purpose: key -> unix milliseconds, newest wins.
struct LoginUsage {
    let vaultId: String
    private var map: [String: [String: Int64]] = [:]

    nonisolated static let maxKeys = 20
    nonisolated static let maxAgeDays = 400

    init(vaultId: String) { self.vaultId = vaultId }

    nonisolated private static func fileURL(_ vaultId: String) -> URL? {
        let safe = String(vaultId.unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) || $0 == "-" || $0 == "_" })
        guard !safe.isEmpty, let c = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId) else { return nil }
        return c.appendingPathComponent("usage", isDirectory: true).appendingPathComponent(safe + ".bin")
    }

    nonisolated static func load(session: PassSession, vaultId: String) -> LoginUsage {
        var u = LoginUsage(vaultId: vaultId)
        guard let url = fileURL(vaultId), let data = try? Data(contentsOf: url),
              let json = try? session.openItem(vaultId: vaultId, itemId: vaultId, envelope: data),
              let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let raw = o["usage"] as? [String: Any] else { return u }
        for (item, keys) in raw {
            guard let k = keys as? [String: Any] else { continue }
            var m: [String: Int64] = [:]
            for (key, v) in k { if let n = (v as? NSNumber)?.int64Value { m[key] = n } }
            if !m.isEmpty { u.map[item] = m }
        }
        u.prune(now: .now)
        return u
    }

    mutating func record(itemId: String, page: SitePage, at: Date = .now) {
        let ms = Int64(at.timeIntervalSince1970 * 1000)
        var m = map[itemId] ?? [:]
        m[page.host] = max(m[page.host] ?? 0, ms)
        if !page.path.isEmpty { m[page.label] = max(m[page.label] ?? 0, ms) }
        map[itemId] = m
        prune(now: at)
    }

    /// Drops uses older than 400 days and keeps the newest 20 keys per item.
    private mutating func prune(now: Date) {
        let cutoff = Int64(now.timeIntervalSince1970 * 1000) - Int64(Self.maxAgeDays) * 86_400_000
        for (item, keys) in map {
            let kept = keys.filter { $0.value >= cutoff }.sorted { $0.value > $1.value }.prefix(Self.maxKeys)
            if kept.isEmpty { map[item] = nil } else { map[item] = Dictionary(uniqueKeysWithValues: kept.map { ($0.key, $0.value) }) }
        }
    }

    nonisolated private static var debugDate: Date? {
        #if DEBUG
        guard ProcessInfo.processInfo.environment["BB_DEBUG_USAGE"] == "1" else { return nil }
        return Calendar.current.date(from: DateComponents(year: 2026, month: 11, day: 1, hour: 17, minute: 40))
        #else
        return nil
        #endif
    }

    private func date(_ ms: Int64?) -> Date? { ms.map { Date(timeIntervalSince1970: Double($0) / 1000) } }

    /// A use on this exact page (the host key for a page without a path).
    func lastUsed(itemId: String, page: SitePage) -> Date? {
        if let d = Self.debugDate { return d }
        return date(map[itemId]?[page.label])
    }

    func lastUsed(itemId: String, host: String) -> Date? {
        if let d = Self.debugDate { return d }
        return date(map[itemId]?[host])
    }

    /// The newest use of any key.
    func lastUsed(itemId: String) -> Date? {
        if let d = Self.debugDate { return d }
        return date(map[itemId]?.values.max())
    }

    /// Seals through core and writes the vault's file atomically. DEBUG `BB_DEBUG_USAGE=1` writes nothing.
    func save(session: PassSession, vaultId: String) {
        if Self.debugDate != nil { return }
        guard let url = Self.fileURL(vaultId) else { return }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let item: [String: Any] = [
            "v": 2, "type": "note", "title": "usage", "fields": [], "sections": [], "urls": [], "notes": "", "tags": [],
            "favorite": false, "pinned": false, "passkeys": [], "attachments": [], "created": now, "updated": now,
            "usage": map,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: item),
              let json = String(data: data, encoding: .utf8),
              let sealed = try? session.sealItem(vaultId: vaultId, itemId: vaultId, itemJson: json) else { return }
        let fm = FileManager.default
        try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? sealed.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    static func removeAll() {
        guard let c = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId) else { return }
        try? FileManager.default.removeItem(at: c.appendingPathComponent("usage", isDirectory: true))
    }
}

// MARK: ranking

struct RankInput { var id: String; var vaultId: String; var title: String; var urls: [String] }
struct RankedRow: Equatable { var id: String; var lastUsed: Date?; var chipHost: String? }
struct RankedSections: Equatable { var best: [RankedRow]; var recent: [RankedRow]; var other: [RankedRow]; var site: String }

enum LoginRank {
    /// Each login once, in the highest section it qualifies for (PI-S08 / PI-S08b).
    static func sections(_ logins: [RankInput], page: SitePage, usage: [LoginUsage]) -> RankedSections {
        var best: [(RankInput, Int, RankedRow)] = [], recent: [(RankInput, RankedRow)] = [], other: [(RankInput, RankedRow)] = []
        for l in logins {
            let u = usage.first { $0.vaultId == l.vaultId }
            let matches = l.urls.compactMap { url in Site.match(saved: url, page: page).map { (url, $0) } }
            var spec = -1
            var pageUrl: String?
            for (url, m) in matches { if case .page(let s) = m, s > spec { spec = s; pageUrl = url } }
            let exact = u?.lastUsed(itemId: l.id, page: page)
            let onHost = u?.lastUsed(itemId: l.id, host: page.host)
            let any = u?.lastUsed(itemId: l.id)
            func chip(_ url: String?) -> String? {
                guard let h = (url ?? l.urls.first).flatMap({ Site.host(of: $0) }), h != page.host else { return nil }
                return h
            }
            if pageUrl != nil || exact != nil {
                best.append((l, spec, RankedRow(id: l.id, lastUsed: exact ?? onHost ?? any, chipHost: chip(pageUrl))))
            } else if let onHost {
                recent.append((l, RankedRow(id: l.id, lastUsed: onHost, chipHost: chip(matches.first?.0))))
            } else if let first = matches.first {
                other.append((l, RankedRow(id: l.id, lastUsed: any, chipHost: chip(first.0))))
            }
        }
        func byTitle(_ a: RankInput, _ b: RankInput) -> Bool { a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending }
        best.sort { a, b in
            if a.1 != b.1 { return a.1 > b.1 }
            if a.2.lastUsed != b.2.lastUsed { return (a.2.lastUsed ?? .distantPast) > (b.2.lastUsed ?? .distantPast) }
            return byTitle(a.0, b.0)
        }
        recent.sort { a, b in
            if a.1.lastUsed != b.1.lastUsed { return (a.1.lastUsed ?? .distantPast) > (b.1.lastUsed ?? .distantPast) }
            return byTitle(a.0, b.0)
        }
        other.sort { a, b in
            if a.1.lastUsed != b.1.lastUsed { return (a.1.lastUsed ?? .distantPast) > (b.1.lastUsed ?? .distantPast) }
            return byTitle(a.0, b.0)
        }
        return RankedSections(best: best.map { $0.2 }, recent: recent.map { $0.1 }, other: other.map { $0.1 },
                              site: Site.registrableDomain(page.host) ?? page.host)
    }

    /// "Used today", "Used yesterday", "Used n days ago" to 13 days, "Used n weeks ago" to 8 weeks, then months, then years.
    static func usedLabel(_ date: Date, now: Date) -> String {
        let cal = Calendar.current
        let days = max(cal.dateComponents([.day], from: cal.startOfDay(for: date), to: cal.startOfDay(for: now)).day ?? 0, 0)
        func plural(_ n: Int, _ unit: String) -> String { "Used \(n) \(unit)\(n == 1 ? "" : "s") ago" }
        switch days {
        case 0: return "Used today"
        case 1: return "Used yesterday"
        case 2...13: return plural(days, "day")
        case 14...56: return plural(days / 7, "week")
        case 57..<365: return plural(days / 30, "month")
        default: return plural(days / 365, "year")
        }
    }
}
