import Foundation

/// Debug-only: creates a throwaway account with a vault of sample logins on the localhost dev API, writes
/// its master key to a file, and exits. Driven by scripts/ios-seed.sh; compiled out of Release.
enum DebugSeed {
    static func runIfRequested() async {
        #if DEBUG
        let env = ProcessInfo.processInfo.environment
        guard let email = env["BB_SEED_EMAIL"], let password = env["BB_SEED_PASSWORD"], let out = env["BB_SEED_OUT"] else { return }
        let base = AppModel.apiBase
        precondition(base.hasPrefix("http://localhost") || base.hasPrefix("http://127.0.0.1"), "seed runs against localhost only")
        let codeFile = env["BB_SEED_CODE_FILE"] ?? ""
        let result: String = await Task.detached {
            do {
                let fetch = URLSessionFetch(base: base)
                let su = try signUpStart(fetch: fetch, email: email)
                // The signup mail's code: scripts/ios-seed.sh drops it into codeFile (from the dev API's console mail).
                var code = ""
                for _ in 0..<90 {
                    if let c = try? String(contentsOfFile: codeFile, encoding: .utf8), !c.isEmpty { code = c.trimmingCharacters(in: .whitespacesAndNewlines); break }
                    try await Task.sleep(nanoseconds: 1_000_000_000)
                }
                try su.verifyEmail(code: code)
                try su.acceptTerms()
                // The master key comes first: words, confirm 3, then the password.
                let phrase = try su.phrase()
                let positions = try su.challengePositions()
                let words = phrase.split(separator: " ").map(String.init)
                try su.confirmWords(words: positions.map { words[Int($0) - 1] })
                try su.setPassword(password: password)
                let s = try su.finish(deviceName: "iPhone simulator")
                let vault = try s.createVault(name: "Personal", icon: "")
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                func f(_ n: String, _ k: String, _ v: String) -> String {
                    "{\"id\":\"\(newId())\",\"name\":\"\(n)\",\"kind\":\"\(k)\",\"value\":\"\(v)\"}"
                }
                func item(_ type: String, _ title: String, _ fields: [String], url: String? = nil, totp: String? = nil, notes: String = "") -> String {
                    "{\"v\":2,\"type\":\"\(type)\",\"title\":\"\(title)\",\"fields\":[\(fields.joined(separator: ","))],\"urls\":[\(url.map { "\"\($0)\"" } ?? "")],\(totp.map { "\"totp\":\"\($0)\"," } ?? "")\"notes\":\"\(notes)\",\"tags\":[],\"favorite\":false,\"pinned\":false,\"passkeys\":[],\"attachments\":[],\"created\":\(now - 86_400_000 * 30),\"updated\":\(now)}"
                }
                let seeds = [
                    item("login", "Northwind CRM", [f("username", "text", "anna@northwind.studio"), f("password", "hidden", "correct-horse-staple-9")], url: "crm.northwind.studio", totp: "JBSWY3DPEHPK3PXP", notes: "Ask Mara for the staging seat. Rotate in March."),
                    item("login", "Billing portal", [f("username", "text", "anna@northwind.studio"), f("password", "hidden", "b1ll-p0rtal-Xq7")], url: "billing.northwind.studio"),
                    item("login", "Domain registrar", [f("username", "text", "studio-admin"), f("password", "hidden", "dom4in-reg-77")], url: "registrar.example.com"),
                    item("login", "Studio Wiki", [f("username", "text", "anna"), f("password", "hidden", "wiki-wiki-2026")], url: "wiki.northwind.studio"),
                    item("note", "Deploy keys", [f("API_TOKEN", "hidden", "tok_123"), f("REGISTRY_TOKEN", "hidden", "tok_456")]),
                ]
                // BB_SEED_COUNT=1243 (pass-ios-launch 90): extra generated logins up to that many items in all, for the lag measurement.
                var more: [String] = []
                if let n = Int(env["BB_SEED_COUNT"] ?? ""), n > seeds.count {
                    for i in 0..<(n - seeds.count) {
                        let host = "site\(i % 400).example\(i % 7).com"
                        more.append(item("login", "Seed login \(i) \(host)", [f("username", "text", "user\(i)@example.com"), f("password", "hidden", "pw-\(i)-Zk3q9x")], url: host, totp: i % 9 == 0 ? "JBSWY3DPEHPK3PXP" : nil, notes: "seeded"))
                    }
                }
                for s2 in seeds + more { _ = try s.saveItem(vaultId: vault.id, itemId: newId(), itemJson: s2, baseRevision: 0) }
                s.signOut()
                return "phrase: \(phrase)\n"
            } catch { return "error: \(AppModel.message(error)) (\(error))\n" }
        }.value
        try? result.write(toFile: out, atomically: true, encoding: .utf8)
        exit(result.hasPrefix("error") ? 1 : 0)
        #endif
    }
}
