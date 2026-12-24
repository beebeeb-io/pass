import Foundation
import BeebeebAccountKit

private func coreDefaultCatalog() -> String { defaultCatalog() }

/// The package paywall's view of core (`PlanBackend`), wired to the uniffi functions and the signed-in `PassSession`.
/// Every call goes through the Rust core; no Swift HTTP call.
struct PassPlanBackend: PlanBackend {
    /// The live session, read on the main actor at each call (the app replaces its session on sign-out).
    let session: @MainActor () -> PassSession

    func catalog() async throws -> String {
        let base = await MainActor.run { AppModel.apiBase }
        return try await Task.detached { try Self.mapped { try billingCatalog(fetch: URLSessionFetch(base: base)) } }.value
    }

    func defaultCatalog() -> String { coreDefaultCatalog() }

    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers {
        let store = String(data: try JSONEncoder().encode(products), encoding: .utf8) ?? "[]"
        let json = try Self.mapped { try offersMerge(catalogJson: catalogJSON, source: source, app: app, storeProductsJson: store) }
        return try JSONDecoder().decode(Offers.self, from: Data(json.utf8))
    }

    func accountToken() async throws -> String {
        let s = await MainActor.run { session() }
        return try await Task.detached { try Self.mapped { try s.appleAccountToken() } }.value
    }

    func submit(jws: String) async throws {
        let s = await MainActor.run { session() }
        try await Task.detached { try Self.mapped { try s.appleSubmitTransaction(jws: jws) } }.value
    }

    func heldPlan() async throws -> HeldPlan? {
        let s = await MainActor.run { session() }
        let json = try await Task.detached { try Self.mapped { try s.applePlanState() } }.value
        // A source this version does not know is a plan that cannot be asked about: nothing is sold.
        guard let state = PlanState.parse(json), state.source != .unknown else { throw AccountKitError(code: "no plan") }
        return state.held
    }

    private static func mapped<T>(_ body: () throws -> T) throws -> T {
        do { return try body() } catch { throw accountError(error) }
    }

    /// core's error as the package's: the server's JSON body gives the `code` (`error`) and, on an other-account refusal
    /// (`apple_account_mismatch` / `apple_transaction_owned`), the top-level `owner_email_masked`. Without a body the raw
    /// text is the code, so substring checks (`managed_on_web`) keep working.
    static func accountError(_ e: Error) -> AccountKitError {
        if e is AccountKitError, let k = e as? AccountKitError { return k }
        let raw: String
        if case PassFfiError.Failed(let m) = e { raw = m } else { raw = "\(e)" }
        if let open = raw.firstIndex(of: "{"),
           let obj = (try? JSONSerialization.jsonObject(with: Data(raw[open...].utf8))) as? [String: Any],
           let code = obj["error"] as? String {
            return AccountKitError(code: code, ownerEmailMasked: obj["owner_email_masked"] as? String)
        }
        return AccountKitError(code: raw)
    }
}
