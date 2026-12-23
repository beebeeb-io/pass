import Foundation

/// The HttpFetch callback over URLSession. uniffi calls it from the thread that called the session
/// method (never the main thread), so it blocks on a semaphore until the reply is in.
final class URLSessionFetch: HttpFetch {
    private let base: String
    private let session: URLSession
    private let lock = NSLock()
    private var lastToken: String?
    private var retired: String?   // taken for sign-out: a late request with it must not become `lastToken` again

    init(base: String) {
        self.base = base
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = 30
        cfg.httpCookieStorage = nil
        self.session = URLSession(configuration: cfg)
    }

    private func send(_ method: String, _ path: String, body: Data?, contentType: String?, token: String?,
                      headers: [String: String]) throws -> (UInt16, Data) {
        if let token { lock.lock(); if token != retired { lastToken = token }; lock.unlock() }
        guard let url = URL(string: base + path) else { throw FetchError.Network(message: "bad url") }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.httpBody = body
        if let ct = contentType { req.setValue(ct, forHTTPHeaderField: "Content-Type") }
        if let token { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        for (k, v) in headers { req.setValue(v, forHTTPHeaderField: k) }
        let sem = DispatchSemaphore(value: 0)
        var result: Result<(UInt16, Data), Error> = .failure(FetchError.Network(message: "no response"))
        session.dataTask(with: req) { data, resp, err in
            if let err { result = .failure(FetchError.Network(message: err.localizedDescription)) }
            else if let http = resp as? HTTPURLResponse { result = .success((UInt16(http.statusCode), data ?? Data())) }
            sem.signal()
        }.resume()
        sem.wait()
        return try result.get()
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

    /// Best-effort server-side revoke (POST /v1/auth/logout) with the last token the session used. The
    /// uniffi session has no remote sign-out, so the host does it; blocking, call off the main thread.
    func revoke() { if let t = takeToken() { revoke(token: t) } }

    /// Takes the token out for a sign-out that has to wait first: a sign-in meanwhile sets its own, which stays.
    func takeToken() -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let t = lastToken else { return nil }
        lastToken = nil; retired = t
        return t
    }

    func revoke(token t: String) {
        _ = try? send("POST", "/v1/auth/logout", body: nil, contentType: nil, token: t, headers: [:])
    }
}
