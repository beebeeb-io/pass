import Foundation

// Shared site matching and login usage (task 57). Compiled into the app and the AutoFill extension.
// Foundation has no public-suffix API (checked in the iOS 26 SDK), so the multi-label suffixes are embedded below.

/// A page or app asking for a login: host plus path (empty for a domain identifier), and the origin's scheme and
/// effective port (the scheme's default port filled in; nil only for a scheme without a known default).
struct SitePage: Equatable {
    var host: String
    var path: String
    var scheme: String = "https"
    var port: Int? = 443
    var label: String { host + path }

    /// "scheme://host[:port]", the port only when it is not the scheme's default.
    var origin: String {
        let h = host.contains(":") ? "[" + host + "]" : host
        let p = port.map { $0 == Site.defaultPort(scheme) ? "" : ":\($0)" } ?? ""
        return scheme + "://" + h + p
    }

    /// How a new login saved for this page stores its website: host + path for https on 443 (a saved website with no
    /// scheme reads as https), else the full origin, so a plain-http or other-port login stays exact for its page.
    var savedWebsite: String {
        scheme == "https" && port == 443 ? label : origin + path
    }

    /// "Add this site to the login" (114): the full host with its port, no path, so one tap covers the whole site.
    /// https on 443 is the bare host; any other scheme or port keeps the origin (`https://host:8989`), so `needsWebsite`
    /// is false for this page afterwards.
    var savedHost: String {
        scheme == "https" && port == 443 ? host : origin
    }

    /// `urls` with this page's host added (once). Unchanged when the login already covers the page.
    func addingHost(to urls: [String]) -> [String] {
        Site.needsWebsite(urls: urls, page: self) ? urls + [savedHost] : urls
    }
}

/// An app asking for a login with no trusted website beside it (iOS 26.2's `.app` identifier): its App ID exactly as iOS
/// gives it, and its display name ("" when iOS gave none). Never a website: it is matched only against a login's `apps`.
struct AppPage: Equatable {
    let id: String
    let name: String
    /// What the sheet shows for the app: its name, else its id.
    var label: String { name.isEmpty ? id : name }
}

/// The item key `apps` on a login's raw JSON (pass-ios-app-autofill). Both writers keep every other key as it is, never
/// touch `urls`, and change `updated` only when they change `apps`.
enum AppLinks {
    /// The usage key an app's uses are recorded under (beside the hosts, never equal to one).
    nonisolated static func usageKey(_ appId: String) -> String { "app:" + appId }

    nonisolated private static func entryId(_ e: Any) -> String? { (e as? [String: Any])?["id"] as? String }

    /// `raw` with `app` in its `apps` (added once: an id already there leaves `raw` exactly as it was).
    nonisolated static func linked(_ raw: [String: Any], app: AppPage, now: Int64) -> [String: Any] {
        guard !app.id.isEmpty else { return raw }
        let apps = raw["apps"] as? [Any] ?? []
        if apps.contains(where: { entryId($0) == app.id }) { return raw }
        var out = raw
        let entry: [String: Any] = ["id": app.id, "name": app.name, "added": now]
        out["apps"] = apps + [entry as Any]
        out["updated"] = now
        return out
    }

    /// `raw` without the app `appId` in its `apps` (not linked: `raw` exactly as it was).
    nonisolated static func unlinked(_ raw: [String: Any], appId: String, now: Int64 = Int64(Date().timeIntervalSince1970 * 1000)) -> [String: Any] {
        guard let apps = raw["apps"] as? [Any], apps.contains(where: { entryId($0) == appId }) else { return raw }
        var out = raw
        out["apps"] = apps.filter { entryId($0) != appId }
        out["updated"] = now
        return out
    }

    nonisolated static func isLinked(_ apps: [LinkedApp], appId: String) -> Bool { apps.contains { $0.id == appId } }
}

/// What the system says an `ASCredentialServiceIdentifier` is (F1). The SDK (iOS 27.2) has `.domain`, `.URL` and,
/// since iOS 26.2, `.app` (an App ID, verified against no domain). Only the first two may name a site.
enum SiteIdentifierKind: Equatable {
    case url
    case domain
    /// `.app` or a kind this build does not know: never a site, never a Best Match, never filled without a tap.
    case untrusted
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
    /// Scheme and port come from the string (none: https on 443).
    nonisolated static func page(of identifier: String) -> SitePage? {
        guard let p = parts(of: identifier) else { return nil }
        return SitePage(host: p.host, path: p.path, scheme: p.scheme, port: p.port)
    }

    /// The asking page for a service identifier of a known kind. `.url` is read as an origin (scheme, host, port, path);
    /// `.domain` is a domain: https on the default port, no path; `.untrusted` is no page at all (the sheet then shows
    /// only the searchable list and nothing is saved as a website).
    nonisolated static func page(of identifier: String, kind: SiteIdentifierKind) -> SitePage? {
        switch kind {
        case .url: return page(of: identifier)
        case .domain:
            guard let p = parts(of: identifier) else { return nil }
            return SitePage(host: p.host, path: "", scheme: "https", port: 443)
        case .untrusted: return nil
        }
    }

    nonisolated static func defaultPort(_ scheme: String) -> Int? {
        switch scheme { case "https", "wss": return 443; case "http", "ws": return 80; default: return nil }
    }

    nonisolated private static func parts(of s: String) -> (scheme: String, host: String, port: Int?, path: String)? {
        // Scheme and host are case-insensitive; the path is not ("/Orgs/X" and "/orgs/x" can be two pages).
        let raw = s.trimmingCharacters(in: .whitespaces)
        guard !raw.isEmpty else { return nil }
        let withScheme = raw.contains("://") ? raw : "https://" + raw
        guard let c = URLComponents(string: withScheme), var h = c.host?.lowercased(), !h.isEmpty else { return nil }
        if h.hasPrefix("www.") { h.removeFirst(4) }
        let scheme = (c.scheme ?? "https").lowercased()
        var path = c.path
        while path.hasSuffix("/") { path.removeLast() }
        return (scheme, h, c.port ?? defaultPort(scheme), path)
    }

    /// Same scheme and same effective port: the saved website and the page are one origin (with equal hosts).
    nonisolated private static func sameOrigin(_ s: (scheme: String, host: String, port: Int?, path: String), _ page: SitePage) -> Bool {
        s.scheme == page.scheme && s.port == page.port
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

    /// `.page`: same origin (scheme, host, effective port) and the saved path a prefix of the page's path on a segment
    /// boundary (any saved path when the page has none). `.site`: same registrable domain otherwise (a same-host login
    /// for another scheme or port included). nil: no match.
    nonisolated static func match(saved url: String, page: SitePage) -> SiteMatch? {
        guard !page.host.isEmpty, let s = parts(of: url), !isPublicSuffix(s.host) else { return nil }
        if s.host == page.host {
            if !sameOrigin(s, page) { return .site }
            if page.path.isEmpty || s.path.isEmpty || page.path == s.path || page.path.hasPrefix(s.path + "/") {
                return .page(specificity: segments(s.path))
            }
            return isPublicSuffix(page.host) ? nil : .site
        }
        if let a = registrableDomain(s.host), a == registrableDomain(page.host) { return .site }
        return nil
    }

    /// One-time codes are offered only on the saved host and its subdomains, never on a sibling of the same registrable domain
    /// (the short public-suffix list here cannot tell `bank.co.at` from `evil.co.at`). `www.` is ignored on both sides.
    nonisolated static func offersCode(saved url: String, onHost host: String) -> Bool {
        guard let s = parts(of: url), !host.isEmpty, !isPublicSuffix(s.host) else { return false }
        let h = host.lowercased()
        // A single-label saved host (`localhost`, `com`) offers a code only on itself, never on its "subdomains".
        return h == s.host || (s.host.contains(".") && h.hasSuffix("." + s.host))
    }

    /// The group a saved URL falls in for the asking page (the ranking rule below), nil when it does not match at all.
    /// `depth` is the saved path's segment count for `.page` (the longest prefix wins), else 0.
    nonisolated static func tier(saved url: String, page: SitePage) -> (tier: MatchTier, depth: Int)? {
        guard !page.host.isEmpty, let s = parts(of: url), !isPublicSuffix(s.host) else { return nil }
        if s.host == page.host {
            // Another scheme or port on the same host (https saved, http asked; :8443): listed, never a Best Match.
            if !sameOrigin(s, page) { return (.hostOtherOrigin, 0) }
            if !s.path.isEmpty, page.path == s.path || page.path.hasPrefix(s.path + "/") { return (.page, segments(s.path)) }
            return (.host, 0)
        }
        guard let a = registrableDomain(s.host), a == registrableDomain(page.host) else { return nil }
        // gist.github.com on github.com, or b.example.com on a.b.example.com; the bare registrable domain is `.domain`.
        let nested = s.host.hasSuffix("." + page.host) || (s.host != a && page.host.hasSuffix("." + s.host))
        return (nested ? .subdomain : .domain, 0)
    }

    /// Whether filling a login with these saved websites on `page` should offer to add the page's website: the page is
    /// a trusted site (non-empty host; an untrusted or app identifier has none) and no saved website has the same host
    /// (`www.` ignored) and origin. A subdomain, the registrable domain, another scheme or port, all still need it.
    nonisolated static func needsWebsite(urls: [String], page: SitePage) -> Bool {
        guard !page.host.isEmpty else { return false }
        return !urls.contains { u in
            guard let s = parts(of: u) else { return false }
            return s.host == page.host && sameOrigin(s, page)
        }
    }

    /// How many path segments a saved URL has (0 for a bare host or an unreadable URL).
    nonisolated static func pathDepth(of url: String) -> Int { parts(of: url).map { segments($0.path) } ?? 0 }
}

// MARK: usage

/// Last use per item per key (the host, and host + path), one per vault. Stored by core (`recordUse` / `lastUsed`),
/// sealed with the vault key and synced with the vault, so "Recently used here" follows the person across devices.
/// The old per-vault sealed file in the app group is merged in once (newest wins), then deleted.
struct LoginUsage {
    typealias UsageMap = [String: [String: Int64]]

    let vaultId: String
    private var map: UsageMap = [:]
    /// Uses recorded since load, not yet handed to core.
    private var pending: [(item: String, key: String, ms: Int64)] = []

    nonisolated static let maxKeys = 20
    nonisolated static let maxAgeDays = 400

    init(vaultId: String) { self.vaultId = vaultId }

    nonisolated private static func fileURL(_ vaultId: String) -> URL? {
        let safe = String(vaultId.unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) || $0 == "-" || $0 == "_" })
        guard !safe.isEmpty, let c = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId) else { return nil }
        return c.appendingPathComponent("usage", isDirectory: true).appendingPathComponent(safe + ".bin")
    }

    /// Merges `local` into `synced`, newest time per (item, key) winning. `push` is every entry whose time beats
    /// (or is missing from) `synced`: what core must still be told.
    nonisolated static func merge(local: UsageMap, into synced: UsageMap) -> (merged: UsageMap, push: [(item: String, key: String, ms: Int64)]) {
        var merged = synced
        var push: [(item: String, key: String, ms: Int64)] = []
        for (item, keys) in local {
            for (key, ms) in keys where ms > (merged[item]?[key] ?? Int64.min) {
                merged[item, default: [:]][key] = ms
                push.append((item, key, ms))
            }
        }
        return (merged, push)
    }

    enum LegacyRead { case ok(UsageMap), corrupt, unreadable }

    /// A wrong key or damaged bytes: the file can never be read, so it may go. Anything else (a locked session, an I/O
    /// error) is only "not now" and the file stays.
    nonisolated static func isDecodeFailure(_ e: Error) -> Bool {
        if case PassFfiError.Failed(let m) = e { let l = m.lowercased(); return l.contains("decryption failed") || l.contains("bad format") }
        return false
    }

    /// The old file's map; `.corrupt` only when it is certainly unusable, `.unreadable` when it could not be opened now.
    nonisolated private static func readLegacy(session: PassSession, vaultId: String, url: URL) -> LegacyRead {
        guard let data = try? Data(contentsOf: url) else { return .unreadable }
        let json: String
        do { json = try session.openItem(vaultId: vaultId, itemId: vaultId, envelope: data) }
        catch { return isDecodeFailure(error) ? .corrupt : .unreadable }
        guard let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let raw = o["usage"] as? [String: Any] else { return .corrupt }
        var out: UsageMap = [:]
        for (item, keys) in raw {
            guard let k = keys as? [String: Any] else { continue }
            var m: [String: Int64] = [:]
            for (key, v) in k { if let n = (v as? NSNumber)?.int64Value { m[key] = n } }
            if !m.isEmpty { out[item] = m }
        }
        return .ok(out)
    }

    nonisolated static func load(session: PassSession, vaultId: String) -> LoginUsage {
        var u = LoginUsage(vaultId: vaultId)
        let synced = (try? session.lastUsed(vaultId: vaultId)) ?? [:]
        u.map = synced
        // First launch after the update: fold the old file in, tell core, and only then delete the file.
        if let url = fileURL(vaultId), FileManager.default.fileExists(atPath: url.path) {
            switch readLegacy(session: session, vaultId: vaultId, url: url) {
            case .ok(let local):
                let r = merge(local: local, into: synced)
                var ok = true
                for p in r.push {
                    do { try session.recordUse(vaultId: vaultId, itemId: p.item, key: p.key, atMs: p.ms) } catch { ok = false; break }
                }
                if ok { u.map = r.merged; try? FileManager.default.removeItem(at: url) }
            case .corrupt:
                try? FileManager.default.removeItem(at: url)   // wrong key or damaged: nothing to keep
            case .unreadable:
                break   // locked or not readable right now: keep it for the next load
            }
        }
        u.prune(now: .now)
        return u
    }

    /// A use in an app (its App ID's own key, never a host).
    mutating func record(itemId: String, app: AppPage, at: Date = .now) {
        let ms = Int64(at.timeIntervalSince1970 * 1000), key = AppLinks.usageKey(app.id)
        var m = map[itemId] ?? [:]
        m[key] = max(m[key] ?? 0, ms)
        pending.append((itemId, key, ms))
        map[itemId] = m
        prune(now: at)
    }

    mutating func record(itemId: String, page: SitePage, at: Date = .now) {
        let ms = Int64(at.timeIntervalSince1970 * 1000)
        var m = map[itemId] ?? [:]
        m[page.host] = max(m[page.host] ?? 0, ms)
        pending.append((itemId, page.host, ms))
        if !page.path.isEmpty { m[page.label] = max(m[page.label] ?? 0, ms); pending.append((itemId, page.label, ms)) }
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

    /// The last use in an app.
    func lastUsed(itemId: String, appId: String) -> Date? {
        if let d = Self.debugDate { return d }
        return date(map[itemId]?[AppLinks.usageKey(appId)])
    }

    /// The newest use of any key.
    func lastUsed(itemId: String) -> Date? {
        if let d = Self.debugDate { return d }
        return date(map[itemId]?.values.max())
    }

    /// Hands the uses recorded since load to core (offline-safe: core queues them for the next sync).
    /// DEBUG `BB_DEBUG_USAGE=1` writes nothing.
    func save(session: PassSession, vaultId: String) {
        if Self.debugDate != nil { return }
        for p in pending { try? session.recordUse(vaultId: vaultId, itemId: p.item, key: p.key, atMs: p.ms) }
    }

    static func removeAll() {
        guard let c = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId) else { return }
        try? FileManager.default.removeItem(at: c.appendingPathComponent("usage", isDirectory: true))
    }
}

// MARK: ranking

// THE RANKING RULE (pass-ios-launch 06). One rule orders the AutoFill sheet, the one-time-code sheet and QuickType:
//   1. a login saved for this exact page: same host and the saved path a prefix of the page's path on a segment
//      boundary; the longest prefix wins
//   2. a login saved for this exact host (any other path, or none)
//   (groups 1 and 2 need the same origin: scheme, host and effective port; a saved website with no scheme is https)
//   2b. a login saved for this host with another scheme or port (https saved, http asked; :8443): never Best match
//   3. a login saved for a subdomain of this host (or for a parent host that is not the bare registrable domain)
//   4. a login saved for the registrable domain (or another host under it)
//   5. a login with no matching website that was picked here before (through search)
//   within each group: the most recently used on this host first, then the most recently used on the login's own
//   matching website (a login used on github.com an hour ago comes before a never-used one when gist.github.com
//   asks), then title (case-insensitive), then id.
// Trashed and deleted items never reach this rule: `Decode.items` drops them when the vault is read.
//
// The sheet shows that order cut into PI-S08's sections, never reordered: "Best match" is group 1 (group 2 when no
// login is saved for the page), "Recently used here" is the run of logins used on this host that follows, "Other
// logins for <site>" is the rest.
//
// QuickType: iOS does not tell a provider the page when the identities are written, and it picks the identities for a
// page itself. `quickTypeRank` is the same rule on what is known then: a login saved for a page ranks above one saved
// for the bare host (longer path, higher), then the most recently used on that identity's own host.

/// The rule's groups, best first.
enum MatchTier: Int, Comparable {
    case page, host, hostOtherOrigin, subdomain, domain, usedHere
    static func < (a: MatchTier, b: MatchTier) -> Bool { a.rawValue < b.rawValue }
}

struct RankInput { var id: String; var vaultId: String; var title: String; var urls: [String]; var apps: [String] = [] }
struct RankedRow: Equatable { var id: String; var lastUsed: Date?; var chipHost: String? }
struct RankedSections: Equatable { var best: [RankedRow]; var recent: [RankedRow]; var other: [RankedRow]; var site: String }
/// One login placed by the rule: its group, when it was last used on this host, and the saved website that matched.
struct RankedLogin: Equatable { var id: String; var tier: MatchTier; var depth: Int; var usedHere: Date?; var url: String? }

enum LoginRank {
    /// The rule: every login that matches the page (or was used here), in order.
    static func ordered(_ logins: [RankInput], page: SitePage, usage: [LoginUsage]) -> [RankedLogin] {
        // (the placed login, its title, its last use on the host of the saved website that matched)
        var rows: [(RankedLogin, String, Date)] = []
        for l in logins {
            let u = usage.first { $0.vaultId == l.vaultId }
            let used = u?.lastUsed(itemId: l.id, host: page.host)
            var best: (tier: MatchTier, depth: Int, url: String)?
            for url in l.urls {
                guard let m = Site.tier(saved: url, page: page) else { continue }
                if let b = best, (b.tier, -b.depth) <= (m.tier, -m.depth) { continue }
                best = (m.tier, m.depth, url)
            }
            if let b = best {
                let own = Site.host(of: b.url).flatMap { u?.lastUsed(itemId: l.id, host: $0) } ?? .distantPast
                rows.append((RankedLogin(id: l.id, tier: b.tier, depth: b.depth, usedHere: used, url: b.url), l.title, own))
            } else if used != nil, !page.host.isEmpty {
                rows.append((RankedLogin(id: l.id, tier: .usedHere, depth: 0, usedHere: used, url: l.urls.first), l.title, .distantPast))
            }
        }
        rows.sort { a, b in
            if a.0.tier != b.0.tier { return a.0.tier < b.0.tier }
            if a.0.depth != b.0.depth { return a.0.depth > b.0.depth }
            if a.0.usedHere != b.0.usedHere { return (a.0.usedHere ?? .distantPast) > (b.0.usedHere ?? .distantPast) }
            if a.2 != b.2 { return a.2 > b.2 }
            let c = a.1.localizedCaseInsensitiveCompare(b.1)
            return c == .orderedSame ? a.0.id < b.0.id : c == .orderedAscending
        }
        return rows.map { $0.0 }
    }

    /// The rule's order cut into the sheet's sections (PI-S08 / PI-S08b): best + recent + other is `ordered`, unchanged.
    static func sections(_ logins: [RankInput], page: SitePage, usage: [LoginUsage]) -> RankedSections {
        let all = ordered(logins, page: page, usage: usage)
        func row(_ r: RankedLogin) -> RankedRow {
            // A same-host login for another scheme or port shows that origin ("http://host", "host:8443") as its chip.
            if r.tier == .hostOtherOrigin, let o = r.url.flatMap({ Site.page(of: $0) }) {
                return RankedRow(id: r.id, lastUsed: r.usedHere, chipHost: o.origin)
            }
            let h = r.url.flatMap { Site.host(of: $0) }
            return RankedRow(id: r.id, lastUsed: r.usedHere, chipHost: h == page.host ? nil : h)
        }
        var rest = all[...]
        var best: [RankedRow] = []
        if let top = rest.first?.tier, top == .page || top == .host {
            let n = rest.prefix { $0.tier == top }.count
            best = rest.prefix(n).map(row); rest = rest.dropFirst(n)
        }
        let n = rest.prefix { $0.usedHere != nil }.count
        return RankedSections(best: best, recent: rest.prefix(n).map(row), other: rest.dropFirst(n).map(row),
                              site: Site.registrableDomain(page.host) ?? page.host)
    }

    /// An app (no trusted website): the logins linked to its App ID, all Best match, the most recently used in that app
    /// first, then title (case-insensitive), then id. No "Recently used here" or "Other logins" section: an App ID is
    /// never matched against a website.
    static func ordered(_ logins: [RankInput], app: AppPage, usage: [LoginUsage]) -> [RankedLogin] {
        let rows = logins.filter { $0.apps.contains(app.id) }.map { l in
            (RankedLogin(id: l.id, tier: .page, depth: 0,
                         usedHere: usage.first { $0.vaultId == l.vaultId }?.lastUsed(itemId: l.id, appId: app.id), url: nil), l.title)
        }
        return rows.sorted { a, b in
            if a.0.usedHere != b.0.usedHere { return (a.0.usedHere ?? .distantPast) > (b.0.usedHere ?? .distantPast) }
            let c = a.1.localizedCaseInsensitiveCompare(b.1)
            return c == .orderedSame ? a.0.id < b.0.id : c == .orderedAscending
        }.map { $0.0 }
    }

    static func sections(_ logins: [RankInput], app: AppPage, usage: [LoginUsage]) -> RankedSections {
        let best = ordered(logins, app: app, usage: usage).map { RankedRow(id: $0.id, lastUsed: $0.usedHere, chipHost: nil) }
        return RankedSections(best: best, recent: [], other: [], site: app.label)
    }

    /// QuickType's `rank` for the identity of one saved website (higher is offered first). Fits 31 bits: the saved
    /// path's depth (0 to 7) above the minutes since 2025 of the last use on that website's host (0 = never used).
    static func quickTypeRank(savedURL: String, lastUsedHere: Date?) -> Int {
        let depth = min(Site.pathDepth(of: savedURL), 7)
        let epoch = 1_735_689_600.0   // 2025-01-01T00:00:00Z
        let minutes = lastUsedHere.map { min(max(Int(($0.timeIntervalSince1970 - epoch) / 60), 0) + 1, (1 << 27) - 1) } ?? 0
        return depth << 27 | minutes
    }

    /// "Used today", "Used yesterday", "Used n days ago" to 13 days, "Used n weeks ago" to 8 weeks, then months, then years.
    static func usedLabel(_ date: Date, now: Date) -> String {
        let cal = Calendar.current
        let days = max(cal.dateComponents([.day], from: cal.startOfDay(for: date), to: cal.startOfDay(for: now)).day ?? 0, 0)
        switch days {
        case 0: return String(localized: "Used today")
        case 1: return String(localized: "Used yesterday")
        case 2...13: return String(localized: "Used \(days) days ago")
        case 14...56:
            let n = days / 7
            return String(localized: "Used \(n) weeks ago")
        case 57..<365:
            let n = days / 30
            return n == 1 ? String(localized: "Used 1 month ago") : String(localized: "Used \(n) months ago")
        default:
            let n = days / 365
            return n == 1 ? String(localized: "Used 1 year ago") : String(localized: "Used \(n) years ago")
        }
    }
}
