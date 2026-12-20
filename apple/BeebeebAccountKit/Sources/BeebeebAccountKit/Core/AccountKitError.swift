import Foundation

/// An account call that failed; `code` is core's `AccountError::code()`.
public struct AccountKitError: Error, Equatable, Sendable {
    public var code: String
    public init(code: String) { self.code = code }
}
