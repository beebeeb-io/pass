import Foundation

/// Decodable of the Offers JSON (beebeeb-account `offers::merge`), the only shape crossing from core to Swift.
public struct Offers: Decodable, Equatable, Sendable {
    public var v: Int
    public var source: String
    public var defaultPlan: String
    public var plans: [OfferPlan]

    public init(v: Int = 1, source: String = "default", defaultPlan: String = "basic", plans: [OfferPlan] = []) {
        self.v = v; self.source = source; self.defaultPlan = defaultPlan; self.plans = plans
    }
    enum CodingKeys: String, CodingKey { case v, source, plans; case defaultPlan = "default_plan" }
}

public struct OfferPlan: Decodable, Equatable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var storageBytes: Int64
    public var storageAmount: String
    public var storageUnit: String
    public var sortOrder: Int
    public var features: [String]
    public var available: Bool
    public var savingsPercent: Int?
    public var periods: [OfferPeriod]

    public init(id: String, name: String, storageBytes: Int64, storageAmount: String, storageUnit: String, sortOrder: Int,
                features: [String] = [], available: Bool = false, savingsPercent: Int? = nil, periods: [OfferPeriod] = []) {
        self.id = id; self.name = name; self.storageBytes = storageBytes; self.storageAmount = storageAmount
        self.storageUnit = storageUnit; self.sortOrder = sortOrder; self.features = features; self.available = available
        self.savingsPercent = savingsPercent; self.periods = periods
    }
    enum CodingKeys: String, CodingKey {
        case id, name, features, available, periods
        case storageBytes = "storage_bytes", storageAmount = "storage_amount", storageUnit = "storage_unit"
        case sortOrder = "sort_order", savingsPercent = "savings_percent"
    }
}

public struct OfferPeriod: Decodable, Equatable, Sendable {
    public var period: String
    public var productID: String
    public var price: String?
    public var currency: String?
    public var displayPrice: String?
    public var perMonth: String?
    public var trialDays: Int?

    public init(period: String, productID: String, price: String? = nil, currency: String? = nil, displayPrice: String? = nil,
                perMonth: String? = nil, trialDays: Int? = nil) {
        self.period = period; self.productID = productID; self.price = price; self.currency = currency
        self.displayPrice = displayPrice; self.perMonth = perMonth; self.trialDays = trialDays
    }
    enum CodingKeys: String, CodingKey {
        case period, price, currency
        case productID = "product_id", displayPrice = "display_price", perMonth = "per_month", trialDays = "trial_days"
    }
}
