import Foundation

/// The HttpFetch callback over URLSession. uniffi calls it from the thread that called the session
/// method (never the main thread), so it blocks on a semaphore until the reply is in.
final class URLSessionFetch: HttpFetch {
    private let base: String
    private let session: URLSession
    private let lock = NSLock()
    private var lastToken: String?
    private var retired: String?   // taken for sign-out: a late request with it must not become `lastToken` again
    /// The `Date` of the server's last answer, and when it came by a clock that runs on in sleep and that nobody can set.
    private var served: (ms: Int64, at: ContinuousClock.Instant)?
    /// Above zero while an unlock runs: the crate's question whether the list is still there is answered here, not by the server.
    private var unlocking = 0
    /// The token of a session that is being locked: a read that was still in line behind the others asks nothing any more.
    private var closing: String?

    /// The sign from the contract (contracts/pass-plan.md in repos/server): this Pass knows the offline state. Here and nowhere else.
    static let planSign = (name: "X-Beebeeb-Capabilities", value: "pass-offline")
    static func sign(_ r: inout URLRequest) { r.setValue(Self.planSign.value, forHTTPHeaderField: Self.planSign.name) }
    /// Set once by the app: true = answered here, as the server does in offline. AutoFill leaves both nil, its `FillFetch` does this itself.
    var stops: (@Sendable (_ method: String, _ path: String) -> Bool)?
    /// The server refused because of the plan. Runs on the thread of the request while the session is locked: never call a session in it.
    var refused: (@Sendable (_ said: PassState, _ method: String, _ path: String) -> Void)?

    init(base: String) {
        self.base = base
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = 30
        cfg.httpCookieStorage = nil
        self.session = URLSession(configuration: cfg)
    }

    /// Runs `work` with the vault-list question answered as "asked later", as `FillFetch` does for AutoFill: an unlock does not wait for the server.
    func unlock<T>(_ work: () throws -> T) rethrows -> T {
        lock.withLock { unlocking += 1 }
        defer { lock.withLock { unlocking -= 1 } }
        return try work()
    }

    private func send(_ method: String, _ path: String, body: Data?, contentType: String?, token: String?,
                      headers: [String: String]) throws -> (UInt16, Data) {
        // The logout is the last request with its token: a sign-in meanwhile keeps its own.
        if let token, path != "/v1/auth/logout" { lock.lock(); if token != retired { lastToken = token }; lock.unlock() }
        if path.hasPrefix("/v1/pass/"), stops?(method, path) == true { return (403, Data(#"{"error":"pass_sync_stopped"}"#.utf8)) }
        if method == "GET", path == "/v1/pass/vaults", lock.withLock({ unlocking > 0 }) { throw FetchError.Network(message: "asked later") }
        if method == "GET", let token, Self.isListRead(path), lock.withLock({ closing == token }) { throw FetchError.Network(message: "locked") }
        guard let url = URL(string: base + path) else { throw FetchError.Network(message: "bad url") }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.httpBody = body
        if let ct = contentType { req.setValue(ct, forHTTPHeaderField: "Content-Type") }
        if let token { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        for (k, v) in headers { req.setValue(v, forHTTPHeaderField: k) }
        if path.hasPrefix("/v1/pass/") { Self.sign(&req) }
        let sem = DispatchSemaphore(value: 0)
        var result: Result<(UInt16, Data), Error> = .failure(FetchError.Network(message: "no response"))
        session.dataTask(with: req) { data, resp, err in
            if let err { result = .failure(FetchError.Network(message: err.localizedDescription)) }
            else if let http = resp as? HTTPURLResponse {
                self.noteTime(http, from: url)
                result = .success((UInt16(http.statusCode), data ?? Data()))
            }
            sem.signal()
        }.resume()
        sem.wait()
        let out = try result.get()
        if path.hasPrefix("/v1/pass/"), out.0 == 403, let said = planRefusal(status: 403, body: String(decoding: out.1, as: UTF8.self), known: nil) {
            refused?(said, method, path)
        }
        return out
    }

    private static let httpDate: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX"); f.timeZone = TimeZone(identifier: "GMT")
        f.dateFormat = "EEE, dd MMM yyyy HH:mm:ss zzz"
        return f
    }()

    /// Only our own server's word: not of a host an answer was redirected to.
    private func noteTime(_ r: HTTPURLResponse, from asked: URL) {
        guard r.url?.host == asked.host, let d = r.value(forHTTPHeaderField: "Date").flatMap(Self.httpDate.date(from:)) else { return }
        lock.lock(); served = (ms: Int64(d.timeIntervalSince1970 * 1000), at: ContinuousClock.now); lock.unlock()
    }

    /// The server's time now, from an answer of the last hour; the clock of the iPhone has no part in it.
    var serverNowMs: Int64? {
        lock.lock(); defer { lock.unlock() }
        guard let served else { return nil }
        let gone = served.at.duration(to: ContinuousClock.now)
        return gone < .seconds(3600) ? served.ms + gone.components.seconds * 1000 : nil
    }

    func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
        let (status, data) = try send(method, path, body: body.map { Data($0.utf8) },
                                      contentType: body == nil ? nil : "application/json", token: token, headers: [:])
        return HttpReply(status: status, body: String(decoding: data, as: UTF8.self))
    }

    func requestWithHeaders(method: String, path: String, body: String?, token: String?,
                            headers: [String: String]) throws -> HttpReply {
        let (status, data) = try send(method, path, body: body.map { Data($0.utf8) },
                                      contentType: body == nil ? nil : "application/json", token: token, headers: headers)
        return HttpReply(status: status, body: String(decoding: data, as: UTF8.self))
    }

    func requestBytes(method: String, path: String, body: Data?, contentType: String?,
                      token: String?) throws -> HttpBytesReply {
        let (status, data) = try send(method, path, body: body, contentType: contentType ?? "application/octet-stream",
                                      token: token, headers: [:])
        return HttpBytesReply(status: status, body: data)
    }

    /// The token of the latest request, for the live socket. Never log or persist it.
    var currentToken: String? { lock.lock(); defer { lock.unlock() }; return lastToken }

    /// Best-effort server-side revoke (POST /v1/auth/logout) with the last token the session used, for
    /// a sign-out that does not wait for the session (`signOutRemote` does); blocking, call off the main thread.
    func revoke() { if let t = takeToken() { revoke(token: t) } }

    /// Takes the token out for a sign-out that has to wait first: a sign-in meanwhile sets its own, which stays.
    func takeToken() -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let t = lastToken else { return nil }
        lastToken = nil; retired = t
        return t
    }

    /// Ends every request that still runs, except a logout: its call fails as without a connection and gives the session back.
    func stopRunning() async {
        for t in await session.allTasks where t.originalRequest?.url?.path.hasSuffix("/v1/auth/logout") != true { t.cancel() }
    }

    /// From the start of a lock until it landed: no new list read goes out with the token of that session.
    func closeReads(_ token: String?) { lock.withLock { closing = token } }

    private static func isListRead(_ path: String) -> Bool {
        if path.contains("/shared-items"), shareGate.withLock({ sharing > 0 }) { return false }
        return path.contains("/v1/pass/") && !path.contains("/items")
    }

    private static let shareGate = NSLock()
    nonisolated(unsafe) private static var sharing = 0
    /// Runs the call that sends a changed item to whoever it was shared with. It reads lists between its writes: a lock lets those
    /// go on, else the other person keeps the old password.
    static func sharing<T>(_ work: () throws -> T) rethrows -> T {
        shareGate.withLock { sharing += 1 }
        defer { shareGate.withLock { sharing -= 1 } }
        return try work()
    }

    /// Ends the list reads that still run, for a lock: a save or a merge goes on, and an item read is not a list read.
    func stopReads() async {
        for t in await session.allTasks {
            let req = t.originalRequest
            guard req?.httpMethod == "GET", let p = req?.url?.path, Self.isListRead(p) else { continue }
            t.cancel()
        }
    }

    func revoke(token t: String) {
        _ = try? send("POST", "/v1/auth/logout", body: nil, contentType: nil, token: t, headers: [:])
    }
}
