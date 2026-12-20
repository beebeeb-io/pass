import SwiftUI

// Signatures of the epic's Interfaces so tasks 08-11 build in parallel. Bodies are empty; each task replaces its stub
// (and moves it out of this file).

@MainActor public final class StoreClient: ObservableObject {
    public enum Load: Equatable, Sendable { case idle, loading, ready, failed }
    public enum Outcome: Equatable, Sendable { case active(String?), pending, otherAccount }

    @Published public var offers = Offers()
    @Published public var load: Load = .idle
    @Published public var buying: String?
    @Published public var restoring = false
    @Published public var message: String?
    @Published public var outcome: Outcome?
    @Published public var delivered = 0
    public var onDelivered: (() -> Void)?
    public var canDeliver: (() -> Bool)?

    public init(backend: any PlanBackend, app: String) {}
    public func start() {}
    public func load() async {}
    public func purchase(productID: String) async {}
    public func restore() async {}
    public func clearOutcome() { outcome = nil }
}

public struct PaywallView: View {
    let store: StoreClient
    let onClose: () -> Void
    let onSignInElsewhere: () -> Void
    public init(store: StoreClient, onClose: @escaping () -> Void, onSignInElsewhere: @escaping () -> Void) {
        self.store = store; self.onClose = onClose; self.onSignInElsewhere = onSignInElsewhere
    }
    public var body: some View { EmptyView() }
}

public struct SignInView: View {
    let backend: any AuthBackend
    let onDone: () -> Void
    let onTrouble: () -> Void
    public init(backend: any AuthBackend, onDone: @escaping () -> Void, onTrouble: @escaping () -> Void) {
        self.backend = backend; self.onDone = onDone; self.onTrouble = onTrouble
    }
    public var body: some View { EmptyView() }
}

public struct SecondFactorView: View {
    let backend: any AuthBackend
    let onDone: () -> Void
    public init(backend: any AuthBackend, onDone: @escaping () -> Void) { self.backend = backend; self.onDone = onDone }
    public var body: some View { EmptyView() }
}

public struct RecoverWordsView: View {
    let backend: any AuthBackend
    let onDone: () -> Void
    public init(backend: any AuthBackend, onDone: @escaping () -> Void) { self.backend = backend; self.onDone = onDone }
    public var body: some View { EmptyView() }
}

public struct SignUpFlowView: View {
    let backend: any AuthBackend
    let onCreated: () -> Void
    public init(backend: any AuthBackend, onCreated: @escaping () -> Void) { self.backend = backend; self.onCreated = onCreated }
    public var body: some View { EmptyView() }
}
