import SwiftUI

public extension View {
    /// `sheet` for everything in a `BBListDetail`, its list and its pages: what is typed in the sheet stays when the window turns or folds.
    /// There the sheet hangs around the list and the page, not in them: the system makes a sheet that hangs in a split view anew when the window
    /// turns (iOS 27.3). So its content gets the environment around the `BBListDetail`, not that of the page. Anywhere else, in the content of a
    /// sheet and on the Mac, this is `sheet`. In a `fullScreenCover` of a page: `sheet` itself.
    func bbSheet<Content: View>(isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil, @ViewBuilder content: @escaping () -> Content) -> some View {
        #if os(iOS)
        modifier(PageSheet(item: Binding(get: { isPresented.wrappedValue ? Shown() : nil }, set: { if $0 == nil { isPresented.wrappedValue = false } }),
                           onDismiss: onDismiss) { _ in content() })
        #else
        sheet(isPresented: isPresented, onDismiss: onDismiss, content: content)
        #endif
    }

    func bbSheet<Item: Identifiable, Content: View>(item: Binding<Item?>, onDismiss: (() -> Void)? = nil, @ViewBuilder content: @escaping (Item) -> Content) -> some View {
        #if os(iOS)
        modifier(PageSheet(item: item, onDismiss: onDismiss, sheet: content))
        #else
        sheet(item: item, onDismiss: onDismiss, content: content)
        #endif
    }
}

#if os(iOS)
private struct Shown: Identifiable { let id = 0 }

/// One `bbSheet` of a page, as long as the page is there.
@MainActor final class SheetOfPage: ObservableObject {
    fileprivate var make: () -> AnyView = { AnyView(EmptyView()) }
    fileprivate var close: () -> Void = {}
    fileprivate var onDismiss: (() -> Void)?
    fileprivate weak var host: SheetHost?

    /// The page made its sheet again: what it closed over can be newer. After this update, as nothing may be told in one.
    fileprivate func again() {
        guard host?.shown?.sheet === self else { return }
        Task { @MainActor in objectWillChange.send() }
    }
}

/// Leaves with the page, and takes the sheet along. Not `onDisappear`: a page disappears for a moment when the window turns.
@MainActor private final class SheetLife: ObservableObject {
    let sheet = SheetOfPage()
    deinit { Task { @MainActor [sheet] in sheet.host?.drop(sheet) } }
}

/// The sheets of the pages in one `BBListDetail`, one at a time.
@MainActor final class SheetHost: ObservableObject {
    struct One: Identifiable {
        let sheet: SheetOfPage, key: AnyHashable
        var id: AnyHashable { [AnyHashable(ObjectIdentifier(sheet)), key] }
    }
    @Published fileprivate var shown: One?
    private var waiting: One?
    /// On their way out: their `onDismiss` runs when they are gone.
    private var leaving: [SheetOfPage] = []

    fileprivate func set(_ sheet: SheetOfPage, _ key: AnyHashable?) {
        sheet.host = self
        if waiting?.sheet === sheet { waiting = nil }
        guard let key else { if shown?.sheet === sheet { leave() }; return }
        let one = One(sheet: sheet, key: key)
        if shown == nil { shown = one } else if shown?.sheet === sheet { if shown?.key != key { shown = one } } else { waiting = one }
    }
    fileprivate func drop(_ sheet: SheetOfPage) { set(sheet, nil) }
    private func leave() {
        if let s = shown?.sheet { leaving.append(s) }
        shown = nil
    }
    /// What the sheet view of the system reads and writes. Written by a swipe down, `dismiss` and Escape.
    fileprivate var binding: Binding<One?> {
        Binding(get: { self.shown }, set: { new in
            guard new == nil, let one = self.shown else { return }
            self.leave()
            one.sheet.close()
        })
    }
    fileprivate func gone() {
        let all = leaving
        leaving = []
        all.forEach { $0.onDismiss?() }
        if shown == nil, let next = waiting { waiting = nil; shown = next }
    }
}

private struct PageSheet<Item: Identifiable, Sheet: View>: ViewModifier {
    @Binding var item: Item?
    let onDismiss: (() -> Void)?
    @ViewBuilder let sheet: (Item) -> Sheet
    @Environment(\.bbSheetHost) private var host
    @StateObject private var life = SheetLife()

    func body(content: Content) -> some View {
        if let host {
            let _ = refresh()
            content.onChange(of: item.map { AnyHashable($0.id) }, initial: true) { _, key in
                if key != nil || life.sheet.host != nil { host.set(life.sheet, key) }
            }
        } else {
            content.sheet(item: $item, onDismiss: onDismiss, content: sheet)
        }
    }

    private func refresh() {
        let mine = life.sheet, binding = $item, sheet = sheet
        if let item { mine.make = { AnyView(sheet(item)) } }   // on its way out it keeps what it showed
        mine.close = { binding.wrappedValue = nil }
        mine.onDismiss = onDismiss
        mine.again()
    }
}

private struct Hosted: View {
    @ObservedObject var sheet: SheetOfPage
    var body: some View { sheet.make() }
}

/// Around the split view of `BBListDetail`: the pages in it hand their sheets over.
struct SheetsOfPages: ViewModifier {
    @StateObject private var host = SheetHost()

    func body(content: Content) -> some View {
        content
            .environment(\.bbSheetHost, host)
            .sheet(item: host.binding, onDismiss: host.gone) { Hosted(sheet: $0.sheet) }
    }
}

private struct SheetHostKey: EnvironmentKey { static let defaultValue: SheetHost? = nil }
extension EnvironmentValues {
    /// nil inside a sheet, so that a sheet on a sheet is one of the system.
    var bbSheetHost: SheetHost? { get { self[SheetHostKey.self] } set { self[SheetHostKey.self] = newValue } }
}
#endif
