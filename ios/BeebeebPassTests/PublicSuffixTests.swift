import XCTest
@testable import Beebeeb_Pass

/// Which sites count as one owner's. A suffix that is missing from the list puts another organisation's logins (and its
/// passkeys, which AutoFill picks with the same match) under "Other logins for this site", one tap from being filled there.
@MainActor
final class PublicSuffixTests: XCTestCase {
    /// Two owners under one public suffix: never the same site. Country suffixes, a wildcard rule, private (hosting) suffixes.
    private static let strangers = [
        ("bank.com.es", "other.com.es"), ("shop.co.hu", "mallory.co.hu"), ("name.com.gr", "other.com.gr"),
        ("alice.duckdns.org", "mallory.duckdns.org"), ("alice.r2.dev", "mallory.r2.dev"), ("a.b.kawasaki.jp", "c.d.kawasaki.jp"),
        ("alice.eu.org", "mallory.eu.org"), ("alice.compute.amazonaws.com.cn", "mallory.compute.amazonaws.com.cn"),
        ("alice.github.io", "mallory.github.io"), ("bank.co.uk", "other.co.uk"), ("alice.wordpress.com", "mallory.wordpress.com"),
    ]

    func testAnotherOwnersLoginIsNeverThisSites() throws {
        for (saved, host) in Self.strangers {
            let page = try XCTUnwrap(Site.page(of: "https://\(host)/login"))
            XCTAssertNil(Site.tier(saved: "https://\(saved)", page: page).map { "\($0.tier)" }, "\(saved) is listed on \(host)")
            XCTAssertNil(Site.match(saved: "https://\(saved)", page: page), "\(saved) matches \(host)")   // the passkey sheet's match
            let login = RankInput(id: "1", vaultId: "v", title: saved, urls: ["https://\(saved)"])
            XCTAssertTrue(LoginRank.ordered([login], page: page, usage: []).isEmpty, "\(saved) is offered on \(host)")
        }
    }

    func testOneOwnersHostsStayOneSite() throws {
        for (saved, host, domain) in [("bank.com.es", "login.bank.com.es", "bank.com.es"), ("login.bank.co.uk", "www2.bank.co.uk", "bank.co.uk"),
                                      ("app.alice.duckdns.org", "alice.duckdns.org", "alice.duckdns.org"), ("gist.github.com", "github.com", "github.com"),
                                      ("mail.northwind.studio", "crm.northwind.studio", "northwind.studio")] {
            let page = try XCTUnwrap(Site.page(of: "https://\(host)"))
            XCTAssertNotNil(Site.tier(saved: "https://\(saved)", page: page), "\(saved) on \(host)")
            XCTAssertEqual(Site.registrableDomain(host), domain)
        }
    }

    /// The service's own site can itself be on the list (duckdns.org, wordpress.com): its login fills there, and only there.
    /// `www.` on such a suffix is another owner (as in `ui/src/site.ts`).
    func testALoginOfTheSuffixsOwnSiteFillsOnThatHostOnly() throws {
        for own in ["duckdns.org", "wordpress.com"] {
            let page = try XCTUnwrap(Site.page(of: "https://\(own)/login")), customer = try XCTUnwrap(Site.page(of: "https://alice.\(own)"))
            let www = try XCTUnwrap(Site.page(of: "https://www.\(own)/login"))
            XCTAssertEqual(Site.tier(saved: "https://\(own)", page: page)?.tier, .host, own)
            XCTAssertEqual(Site.match(saved: "https://\(own)", page: page), .page(specificity: 0), own)
            XCTAssertTrue(Site.offersCode(saved: "https://\(own)", onHost: own), own)
            XCTAssertNil(Site.tier(saved: "https://\(own)", page: customer).map { "\($0.tier)" }, own)
            XCTAssertNil(Site.match(saved: "https://\(own)", page: customer), own)
            XCTAssertFalse(Site.offersCode(saved: "https://\(own)", onHost: "alice.\(own)"), own)
            XCTAssertNil(Site.tier(saved: "https://\(own)", page: www).map { "\($0.tier)" }, own)
            XCTAssertNil(Site.match(saved: "https://\(own)", page: www), own)
            XCTAssertFalse(Site.offersCode(saved: "https://\(own)", onHost: "www.\(own)"), own)
        }
    }

    /// "www." is not ignored when what is left is a public suffix: www.github.io is another owner than github.io
    /// (the same rule as `ui/src/site.ts` and `ui/src/list.ts`).
    func testWwwOnAPublicSuffixIsAnotherOwner() throws {
        for (saved, host) in [("github.io", "www.github.io"), ("www.github.io", "github.io")] {
            let page = try XCTUnwrap(Site.page(of: "https://\(host)/login"))
            XCTAssertNil(Site.tier(saved: "https://\(saved)", page: page).map { "\($0.tier)" }, "\(saved) is listed on \(host)")
            XCTAssertNil(Site.match(saved: "https://\(saved)", page: page), "\(saved) matches \(host)")
            XCTAssertFalse(Site.offersCode(saved: "https://\(saved)", onHost: host), "\(saved) offers its code on \(host)")
        }
        let own = try XCTUnwrap(Site.page(of: "https://www.github.io/login"))
        XCTAssertEqual(Site.tier(saved: "https://www.github.io", page: own)?.tier, .host)   // the same host and no saved path; the web list calls this "page"
        XCTAssertEqual(Site.match(saved: "https://www.github.io", page: own), .page(specificity: 0))
        XCTAssertTrue(Site.offersCode(saved: "https://www.github.io", onHost: "www.github.io"))
    }

    /// From the list's own test vectors (publicsuffix.org, test_psl.txt).
    func testListTestVectors() {
        let vectors: [(String, String?)] = [
            ("com", nil), ("example.com", "example.com"), ("b.example.com", "example.com"), ("biz", nil), ("domain.biz", "domain.biz"),
            ("uk.com", nil), ("example.uk.com", "example.uk.com"), ("a.b.example.uk.com", "example.uk.com"), ("test.ac", "test.ac"),
            ("mm", nil), ("c.mm", nil), ("b.c.mm", "b.c.mm"), ("a.b.c.mm", "b.c.mm"),
            ("jp", nil), ("test.jp", "test.jp"), ("ac.jp", nil), ("test.ac.jp", "test.ac.jp"), ("kyoto.jp", nil), ("test.kyoto.jp", "test.kyoto.jp"),
            ("ide.kyoto.jp", nil), ("a.b.ide.kyoto.jp", "b.ide.kyoto.jp"), ("c.kobe.jp", nil), ("b.c.kobe.jp", "b.c.kobe.jp"),
            ("city.kobe.jp", "city.kobe.jp"), ("www.city.kobe.jp", "city.kobe.jp"),
            ("ck", nil), ("test.ck", nil), ("b.test.ck", "b.test.ck"), ("www.ck", "www.ck"), ("www.www.ck", "www.ck"),
            ("us", nil), ("test.us", "test.us"), ("ak.us", nil), ("test.ak.us", "test.ak.us"), ("k12.ak.us", nil), ("www.test.k12.ak.us", "test.k12.ak.us"),
            ("公司.cn", nil), ("食狮.公司.cn", "食狮.公司.cn"), ("www.食狮.公司.cn", "食狮.公司.cn"),
            ("xn--55qx5d.cn", nil), ("www.xn--85x722f.xn--55qx5d.cn", "xn--85x722f.xn--55qx5d.cn"),
            ("Example.COM", "example.com"), ("127.0.0.1", nil), ("localhost", nil), ("a..com", nil),
        ]
        for (host, want) in vectors { XCTAssertEqual(Site.registrableDomain(host), want, host) }
    }

    /// The lookup is a binary search: a row out of order would silently never be found.
    func testEveryRowIsSortedAndFound() {
        for table in [PublicSuffix.rules, PublicSuffix.hosting] {
            let rows = table.description.split(separator: "\n").map(String.init)
            for (a, b) in zip(rows, rows.dropFirst()) { XCTAssertTrue(a.utf8.lexicographicallyPrecedes(b.utf8), "\(a) before \(b)") }
            for r in rows {
                let labels = r.split(separator: ".").count
                if r.hasPrefix("!") { XCTAssertEqual(PublicSuffix.labelCount(of: String(r.dropFirst())), labels - 1, r) }
                else { XCTAssertEqual(PublicSuffix.labelCount(of: r.replacingOccurrences(of: "*", with: "any-name")), labels, r) }
            }
        }
        XCTAssertGreaterThan(PublicSuffix.rules.utf8CodeUnitCount, 100_000, "the full list")
    }

    /// A fill asks this for every saved website: far under 1 ms each, the first one included.
    func testLookupTakesUnderAMillisecond() {
        let hosts = ["login.bank.com.es", "a.b.c.d.example.co.uk", "alice.duckdns.org", "crm.northwind.studio", "x.y.kawasaki.jp"]
        let clock = ContinuousClock()
        let first = clock.measure { _ = Site.registrableDomain(hosts[0]) }
        let n = 2_000
        let all = clock.measure { for i in 0..<n { _ = Site.registrableDomain(hosts[i % hosts.count]) } }
        let each = all / n
        print("public-suffix first=\(first) each=\(each)")
        XCTAssertLessThan(first, .milliseconds(1))
        XCTAssertLessThan(each, .milliseconds(1))
    }
}
