import SwiftUI

/// A `NavigationLink` for a page that is open in `BBListDetail`: what it pushes goes when another row is chosen and when the page closes. A
/// plain `NavigationLink` there stays on top of the next page, because no path knows of it (iOS 27.3). Anywhere else, a sheet with a stack of its
/// own too, it is a plain one. The page gets the environment of the page that is open, as a plain one does, and what it is given at the tap.
public struct BBLink<Page: View, Label: View>: View {
    private let page: () -> Page
    private let label: () -> Label
    #if os(iOS)
    @Environment(\.bbKnowsPushes) private var isKnown
    #endif

    public init(@ViewBuilder page: @escaping () -> Page, @ViewBuilder label: @escaping () -> Label) {
        self.page = page
        self.label = label
    }

    public var body: some View {
        #if os(iOS)
        if isKnown {
            NavigationLink(value: PushedPage { AnyView(page()) }, label: label)
        } else {
            NavigationLink(destination: page, label: label)
        }
        #else
        NavigationLink(destination: page, label: label)
        #endif
    }
}

public extension View {
    /// `navigationDestination(item:)` for a page that is open in `BBListDetail`, for the same reason as `BBLink`. There the item is nil again as
    /// soon as its page is pushed: that page closes itself with `dismiss`.
    @ViewBuilder func bbDestination<Item: Hashable, Page: View>(item: Binding<Item?>, @ViewBuilder page: @escaping (Item) -> Page) -> some View {
        #if os(iOS)
        modifier(KnownDestination(item: item, page: page))
        #else
        navigationDestination(item: item, destination: page)
        #endif
    }

    /// `navigationDestination(isPresented:)` for a page that is open in `BBListDetail`: see `bbDestination(item:)`.
    func bbDestination<Page: View>(isPresented: Binding<Bool>, @ViewBuilder page: @escaping () -> Page) -> some View {
        bbDestination(item: Binding(get: { isPresented.wrappedValue ? true : nil }, set: { isPresented.wrappedValue = $0 != nil })) { _ in page() }
    }
}

#if os(iOS)
private struct KnownDestination<Item: Hashable, Page: View>: ViewModifier {
    @Binding var item: Item?
    let page: (Item) -> Page
    @Environment(\.bbKnowsPushes) private var isKnown
    @Environment(\.bbPath) private var path

    func body(content: Content) -> some View {
        if isKnown {
            content.onChange(of: item, initial: true) { _, new in
                guard let new else { return }
                item = nil
                path.wrappedValue.append(PushedPage { AnyView(page(new)) })
            }
        } else {
            content.navigationDestination(item: $item, destination: page)
        }
    }
}

struct PushedPage: Hashable {
    private let id = UUID()
    let make: () -> AnyView

    init(_ make: @escaping () -> AnyView) { self.make = make }

    static func == (a: Self, b: Self) -> Bool { a.id == b.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

private struct KnowsPushesKey: EnvironmentKey { static let defaultValue = false }
private struct PathKey: EnvironmentKey { static let defaultValue = Binding.constant(NavigationPath()) }

extension EnvironmentValues {
    /// The stack here puts what a `BBLink` pushes in its path.
    var bbKnowsPushes: Bool { get { self[KnowsPushesKey.self] } set { self[KnowsPushesKey.self] = newValue } }
    /// Only where `bbKnowsPushes` is true.
    var bbPath: Binding<NavigationPath> { get { self[PathKey.self] } set { self[PathKey.self] = newValue } }
}
#endif
