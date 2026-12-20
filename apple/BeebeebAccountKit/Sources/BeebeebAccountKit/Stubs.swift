import SwiftUI

// Signatures of the epic's Interfaces so tasks 08-11 build in parallel. Bodies are empty; each task replaces its stub
// (and moves it out of this file).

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
