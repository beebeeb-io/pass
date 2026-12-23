import Foundation

/// What the paywall needs from core (Pass wires it to uniffi; no FFI in this package).
public protocol PlanBackend: Sendable {
    func catalog() async throws -> String
    func defaultCatalog() -> String
    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers
    func accountToken() async throws -> String
    func submit(jws: String) async throws
    /// The plan the account already holds, wherever it was bought; nil when nobody bills one. Throws when that is not known:
    /// nothing is sold then. `StoreClient.blocking` decides whether a plan bought in this app may be changed on this iPhone.
    func heldPlan() async throws -> HeldPlan?
}

/// A plan this app must not sell next to: one person never pays twice.
public struct HeldPlan: Equatable, Sendable {
    public let planID: String
    public let name: String
    /// Where the plan was bought and how to change it, already localised.
    public let note: String
    /// "Manage subscription"; nil when it is not billed by Apple.
    public let manageURL: URL?
    /// False for a plan without sync, sharing and Send (Free, set by an admin).
    public let hasSync: Bool
    /// Bought in this app: it blocks a purchase only where this iPhone's Apple Account is not the one that pays for it.
    public let boughtInApp: Bool
    /// Apple could not collect and still tries: the plan is not active, and nothing is sold next to it, on any iPhone.
    public let paymentFailed: Bool

    public init(planID: String, name: String, note: String, manageURL: URL?, hasSync: Bool = true, boughtInApp: Bool = false, paymentFailed: Bool = false) {
        self.planID = planID; self.name = name; self.note = note; self.manageURL = manageURL
        self.hasSync = hasSync; self.boughtInApp = boughtInApp; self.paymentFailed = paymentFailed
    }
}
