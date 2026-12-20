import Foundation

/// What the paywall needs from core (Pass wires it to uniffi; no FFI in this package).
public protocol PlanBackend: Sendable {
    func catalog() async throws -> String
    func defaultCatalog() -> String
    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers
    func accountToken() async throws -> String
    func submit(jws: String) async throws
}
