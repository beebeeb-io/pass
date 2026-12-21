import Foundation

/// What StoreClient hands to the backend; encodes to the core `StoreProduct` JSON.
public struct StoreProductInfo: Encodable, Equatable, Sendable {
    public var productID: String
    public var price: String
    public var currency: String
    public var displayPrice: String
    public var trialDays: Int?

    public init(productID: String, price: String, currency: String, displayPrice: String, trialDays: Int? = nil) {
        self.productID = productID; self.price = price; self.currency = currency
        self.displayPrice = displayPrice; self.trialDays = trialDays
    }
    enum CodingKeys: String, CodingKey {
        case price, currency
        case productID = "product_id", displayPrice = "display_price", trialDays = "trial_days"
    }
}
