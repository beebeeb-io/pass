import BeebeebWide
import SwiftUI

/// What is open beside, or on top of, the list of a tab: which page, and how to make it. It lives here and not in the list, so that turning, folding
/// and unfolding keep it. Two are the same when their names are.
struct OpenPage: Hashable {
    /// "item:<id>", "shared:<share id>", "health:reused", "settings:import".
    let id: String
    /// The vault of an item; nil for a page that is in none.
    var vault: String?
    let make: @MainActor () -> AnyView

    init(id: String, vault: String? = nil, make: @escaping @MainActor () -> AnyView) { self.id = id; self.vault = vault; self.make = make }

    static func == (a: OpenPage, b: OpenPage) -> Bool { a.id == b.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

/// The list that stands in the Vaults tab after its first page. A vault is the same place after a rename.
enum VaultPlace: Hashable {
    case all(type: String?)
    case vault(VaultInfo)
    case trash
    case shared

    private var key: String {
        switch self {
        case .all(let type): "all:\(type ?? "")"
        case .vault(let v): "vault:\(v.id)"
        case .trash: "trash"
        case .shared: "shared"
        }
    }
    static func == (a: VaultPlace, b: VaultPlace) -> Bool { a.key == b.key }
    func hash(into hasher: inout Hasher) { hasher.combine(key) }
}

extension OpenPage {
    /// The page of an item, from any list. `onAppear`: what a list counts when it opens.
    static func item(_ row: VaultItem, _ shares: ShareModel, onAppear: @escaping @MainActor () -> Void = {}) -> OpenPage {
        OpenPage(id: "item:\(row.id)", vault: row.vaultId) { AnyView(FocusedItemView(row: row).environmentObject(shares).onAppear(perform: onAppear)) }
    }
    static func shared(_ share: SharedItemRow, _ row: VaultItem, _ shares: ShareModel) -> OpenPage {
        OpenPage(id: "shared:\(share.shareId)") { AnyView(ItemView(row: row, sharedBy: share, page: "shared:\(share.shareId)").environmentObject(shares)) }
    }
}

/// What was typed and chosen in one list. Not in the list itself: the one that slides over a page is the same list a second time.
@MainActor
final class ListMemory: ObservableObject {
    @Published var query = ""
    /// The query the list filters by, a pause in typing later.
    @Published var applied = ""
    @Published var chip = "All"
    @Published var tokens: [SearchToken] = []
    /// Counts the asks for the search field (⌘K).
    @Published var asks = 0
}

enum ListName: Hashable { case home, search, place(VaultPlace) }

/// A sheet that a list asks for. `MainTabs` shows it, so that it stays when the list it came from goes.
enum ListSheet: Identifiable {
    case newItem(vault: String?, ground: Bool)
    case new(NewKind, vault: String)
    case newVault, editVault(VaultInfo), vaults
    case move(VaultItem), delete(VaultItem)
    case share(VaultItem, whole: Bool, ShareModel)

    var id: String {
        switch self {
        case .newItem: "new-item"
        case .new(let kind, _): "new-\(kind.rawValue)"
        case .newVault: "new-vault"
        case .editVault(let v): "edit-\(v.id)"
        case .vaults: "vaults"
        case .move(let row): "move-\(row.id)"
        case .delete(let row): "delete-\(row.id)"
        case .share(let row, _, _): "share-\(row.id)"
        }
    }
}

/// Where the person is, for every tab. One per unlock: `MainTabs` makes it and a lock drops it, so nothing of an open item outlives the lock.
@MainActor
final class PassRouter: ObservableObject {
    @Published var tab = MainTab.home
    /// The page that is open from the list of a tab; nil: only the list.
    @Published var open: [MainTab: OpenPage] = [:]
    /// The account page (Settings, Activity, Export) that stands in the list of a tab.
    @Published var account: [MainTab: AccountRoute] = [:] {
        didSet { for t in MainTab.allCases where account[t] != oldValue[t] { accountPage[t] = nil } }
    }
    /// What is open from that account page. The page of the tab itself waits in `open` until the account page closes.
    @Published private(set) var accountPage: [MainTab: OpenPage] = [:]
    @Published var place: VaultPlace? {
        didSet {
            guard place != oldValue else { return }
            picked = nil; over = nil
            if let place { memories[.place(place)] = nil }
        }
    }
    /// The vault picked since in the sheet "Vaults and types" of the open place.
    @Published var picked: String?
    /// "Shared with me", opened from the list of a vault: Back goes to that vault.
    @Published var over: VaultPlace?
    @Published var sheet: ListSheet?
    @Published var deletingVault: VaultInfo?
    /// Why no vault may be made now.
    @Published var newVaultRefusal: String?
    /// The sidebar is there, not folded into a tab bar.
    var hasSidebar = false
    @Published private var passing: VaultPlace?
    /// Beside the list another page can take the place of an import that runs. A lock drops it with the router: it holds the file.
    private var imports: ImportModel?
    private var memories: [ListName: ListMemory] = [:]

    init(tab: MainTab = .home) { self.tab = tab }

    func importModel() -> ImportModel {
        if let imports, imports.isKept { return imports }
        let new = ImportModel()
        imports = new
        return new
    }

    func memory(_ name: ListName) -> ListMemory {
        if let m = memories[name] { return m }
        let m = ListMemory()
        memories[name] = m
        return m
    }

    func opened(_ tab: MainTab) -> OpenPage? { account[tab] == nil ? open[tab] : accountPage[tab] }
    func show(_ page: OpenPage?, in tab: MainTab) {
        if account[tab] == nil { open[tab] = page } else { accountPage[tab] = page }
    }
    func binding(_ tab: MainTab) -> Binding<OpenPage?> {
        Binding(get: { self.opened(tab) }, set: { self.show($0, in: tab) })
    }

    func arrived() { if passing != nil { passing = nil } }

    /// An item that was deleted or moved from a row, in whichever tab it is open.
    func forget(_ id: String) {
        for t in MainTab.allCases {
            if open[t]?.id == id { open[t] = nil }
            if accountPage[t]?.id == id { accountPage[t] = nil }
        }
    }

    /// Lets go of this page when it is the one that is open.
    @discardableResult func close(_ id: String, in tab: MainTab) -> Bool {
        guard opened(tab)?.id == id else { return false }
        show(nil, in: tab)
        return true
    }

    /// What waits behind an account page hears nothing: a page whose vault or share went away is taken out here.
    func drop(where gone: (OpenPage) -> Bool) {
        for (t, page) in open where account[t] != nil && gone(page) { open[t] = nil }
    }

    func close() {
        open = [:]; account = [:]; place = nil; picked = nil; over = nil
        sheet = nil; deletingVault = nil; newVaultRefusal = nil
        memories = [:]; imports = nil
    }

    /// The vault whose list stands in the Vaults tab.
    var shownVault: String? {
        if let picked { return picked }
        if case .vault(let v) = place { return v.id }
        return nil
    }
    func isShown(_ p: VaultPlace) -> Bool {
        if case .vault(let v) = p { return over == nil && shownVault == v.id }
        return (over ?? place) == p
    }

    /// To the search field: what covers it closes.
    func search(besidePage: Bool) {
        account[.search] = nil
        if !besidePage { open[.search] = nil }
        tab = .search
        memory(.search).asks += 1
    }

    // MARK: the tab bar and the sidebar

    /// The tab that is selected is always one of the four, so that a page stays the same one when the names of the vaults leave the sidebar.
    var side: SideTab { passing.map(SideTab.place) ?? .main(tab) }

    /// `sidebar`: the names of the vaults stand under Vaults there, and the row Vaults itself is its first page.
    func choose(_ new: SideTab, sidebar: Bool) {
        switch new {
        case .main(let t):
            if sidebar {
                if t == .vaults { place = nil }
                if t == .vaults || t == tab { account[t] = nil }
            }
            tab = t
        case .place(let p):
            tab = .vaults
            account[.vaults] = nil
            if place == p { picked = nil; over = nil } else { place = p }
            // Really there for a moment: a selection that never changed is not put back on Vaults.
            passing = p
            Task { try? await Task.sleep(for: .milliseconds(400)); arrived() }
        }
    }
}

/// Opens a page from a list; nil outside a list with a page beside it, and then a `PassLink` pushes as a `NavigationLink` does.
struct OpenPageAction: Equatable {
    let router: PassRouter
    let tab: MainTab
    let openId: String?

    static func == (a: OpenPageAction, b: OpenPageAction) -> Bool { a.router === b.router && a.tab == b.tab && a.openId == b.openId }
    func isOpen(_ id: String) -> Bool { openId == id }
    @MainActor func open(_ page: OpenPage) { router.show(page, in: tab) }
}

private struct OpenPageKey: EnvironmentKey { static let defaultValue: OpenPageAction? = nil }
extension EnvironmentValues {
    /// Set around the list of every tab, and nil again in the page beside it.
    var openPage: OpenPageAction? {
        get { self[OpenPageKey.self] }
        set { self[OpenPageKey.self] = newValue }
    }
}

/// Closes the page with this name when it is the one that is open; false when it is not, and then the page dismisses itself.
struct ClosePageAction {
    let action: @MainActor (String) -> Bool
    init(_ action: @escaping @MainActor (String) -> Bool = { _ in false }) { self.action = action }
    @MainActor func callAsFunction(_ id: String) -> Bool { action(id) }
}

private struct ClosePageKey: EnvironmentKey { static let defaultValue = ClosePageAction() }
extension EnvironmentValues {
    var closePage: ClosePageAction {
        get { self[ClosePageKey.self] }
        set { self[ClosePageKey.self] = newValue }
    }
}

/// What the tabs of `MainTabs` stand for: a tab, or a list in the sidebar of an iPad.
enum SideTab: Hashable { case main(MainTab), place(VaultPlace) }

/// Beside a list from which nothing is open.
struct NothingOpenView: View {
    var body: some View {
        ContentUnavailableView("Select an item", systemImage: "key").accessibilityIdentifier("nothing-open")
    }
}

/// A row that opens a page: a `NavigationLink` with a name. In the list of a tab the router keeps what it opened; on its side the row is marked and
/// has no chevron. Everywhere else it is a plain `NavigationLink`.
struct PassLink<Page: View, Label: View>: View {
    @Environment(\.openPage) private var action
    @Environment(\.bbCloseList) private var closeList
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    private let id: String
    private let vault: String?
    private let showsChevron: Bool
    private let marked: Bool
    private let page: () -> Page
    private let label: () -> Label

    /// `chevron` false: the row shows none in any width. `marked`: its page stands on the right without being opened.
    init(_ id: String, vault: String? = nil, chevron: Bool = true, marked: Bool = false,
         @ViewBuilder page: @escaping () -> Page, @ViewBuilder label: @escaping () -> Label) {
        self.id = id
        self.vault = vault
        showsChevron = chevron
        self.marked = marked
        self.page = page
        self.label = label
    }

    /// A row for a page that is made already.
    init(_ page: OpenPage, @ViewBuilder label: @escaping () -> Label) where Page == AnyView {
        self.init(page.id, vault: page.vault, page: { page.make() }, label: label)
    }

    var body: some View {
        if let action {
            let isOpen = width == .side && (marked || action.isOpen(id))
            Button {
                action.open(OpenPage(id: id, vault: vault) { AnyView(page()) })
                closeList()   // also when it was open already
            } label: {
                HStack(spacing: Space.sm) {
                    label().frame(maxWidth: .infinity, alignment: .leading)
                    if showsChevron, width != .side { RowChevron() }
                }
                .contentShape(Rectangle())
            }
            .foregroundStyle(.primary).tint(t.text)
            .hoverEffect(.highlight)
            .accessibilityAddTraits(isOpen ? .isSelected : [])
            .listRowBackground(isOpen ? t.selection : nil)
        } else {
            BBLink(page: page, label: label).navigationLinkIndicatorVisibility(showsChevron ? .automatic : .hidden)
                .hoverEffect(.highlight)
        }
    }
}

/// The line under a row begins at this view, not at the letter before it.
private struct LineStart: ViewModifier {
    let isOn: Bool
    func body(content: Content) -> some View {
        if isOn { content.alignmentGuide(.listRowSeparatorLeading) { $0[.leading] } } else { content }
    }
}

/// The words of a row: one under the other, and beside each other where one thing has the full width of an iPad or a Duo.
struct RowWords<Title: View, Second: View>: View {
    @Environment(\.bbWidth) private var width
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The second at the end of the line, as wide as it is; else both get half.
    var atEnd = false
    @ViewBuilder let title: () -> Title
    @ViewBuilder let second: () -> Second

    var body: some View {
        let beside = width == .upright && !typeSize.isAccessibilitySize
        let layout = beside ? AnyLayout(HStackLayout(spacing: Space.lg)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
        layout {
            title().fontWeight(beside ? .medium : nil).frame(maxWidth: beside ? .infinity : nil, alignment: .leading).modifier(LineStart(isOn: beside))
            second().frame(maxWidth: beside && !atEnd ? .infinity : nil, alignment: .leading)
        }
        .padding(.vertical, beside ? 6 : 0)
    }
}

/// The chevron the system draws in a row with a `NavigationLink`.
struct RowChevron: View {
    var body: some View {
        Image(systemName: "chevron.forward").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
    }
}
