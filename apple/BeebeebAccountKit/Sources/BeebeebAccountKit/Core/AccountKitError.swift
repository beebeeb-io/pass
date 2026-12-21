import Foundation

/// An account call that failed; `code` is core's `AccountError::code()`.
public struct AccountKitError: Error, Equatable, Sendable {
    public var code: String
    /// The buyer's masked email (`m•••@beebeeb.io`) from the 403 body's `owner_email_masked`, on an other-account refusal.
    public var ownerEmailMasked: String?
    public init(code: String, ownerEmailMasked: String? = nil) { self.code = code; self.ownerEmailMasked = ownerEmailMasked }
}
