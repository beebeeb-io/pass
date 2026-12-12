import SwiftUI
import StoreKit

/// "Sync comes with a plan": the paywall shown in place of the dead end when sync is refused with pass_not_enabled.
/// Same type, buttons and spacing as the Turn-on-sync steps. Prices are StoreKit's localized ones; the app shows no
/// web price and no link to a web checkout.
struct PaywallStep: View {
    @ObservedObject var m: UpgradeModel
    @ObservedObject var store: StoreModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var selected: String?

    private static let benefits: [(icon: String, title: String)] = [
        ("arrow.triangle.2.circlepath", "Sync on all your devices"),
        ("lock", "Still end-to-end encrypted"),
        ("person.2", "Sharing and Send"),
    ]

    private var chosen: Product? { store.products.first { $0.id == (selected ?? store.products.first?.id) } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    VStack(alignment: .leading, spacing: Space.md) {
                        Text("Sync comes with a plan").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("paywall-title").accessibilityAddTraits(.isHeader)
                        Text("Your vault is ready. Choose a plan to turn on sync. Nothing on this iPhone is removed.")
                            .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    }
                    benefits
                    switch store.load {
                    case .idle, .loading: ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.xl).accessibilityIdentifier("paywall-loading")
                    case .failed: failed
                    case .ready: plans
                    }
                    ErrorLine(text: store.message).accessibilityIdentifier("paywall-message")
                    fineprint
                }
                .padding(.top, Space.md)
            }
            .scrollIndicators(.hidden)
            Foot {
                PrimaryButton(title: buyTitle, busy: store.buying != nil, id: "paywall-buy") { if let p = chosen { Task { await store.purchase(p) } } }
                    .disabled(chosen == nil || store.restoring)
                GlassButton(title: store.restoring ? "Restoring…" : "Restore Purchases", id: "paywall-restore") { Task { await store.restore() } }
                    .disabled(store.buying != nil || store.restoring)
                GlassButton(title: "Not now", id: "paywall-close", action: close)
            }
        }
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: close).accessibilityIdentifier("upgrade-back") } }
        .navigationBarBackButtonHidden(true)
        .task { if store.load == .idle { await store.loadProducts() } }
        .onAppear { store.onDelivered = { [weak m] in await m?.planActivated() } }
        .onDisappear { store.onDelivered = nil }
    }

    private var buyTitle: String {
        guard let p = chosen else { return String(localized: "Choose a plan") }
        return store.trialDays[p.id] != nil ? String(localized: "Start free trial") : String(localized: "Subscribe")
    }

    private var benefits: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Every plan includes").font(.footnote.weight(.semibold)).foregroundStyle(t.textSecondary)
            ForEach(Self.benefits, id: \.title) { b in
                Label { Text(LocalizedStringKey(b.title)).font(.body) } icon: { Image(systemName: b.icon).foregroundStyle(t.accentDeep).frame(width: 24) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.lg).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-includes")
    }

    private var failed: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Plans can't be loaded right now. Check your connection and try again.").font(.body).foregroundStyle(t.textSecondary)
            GlassButton(title: "Try again", id: "paywall-reload") { Task { await store.loadProducts() } }
        }
    }

    private var plans: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            ForEach(PassPlans.plans, id: \.self) { plan in
                let rows = store.products.filter { PassPlans.plan(of: $0.id) == plan }
                if !rows.isEmpty {
                    VStack(alignment: .leading, spacing: Space.xs) {
                        Text(rows[0].displayName).font(.headline).accessibilityAddTraits(.isHeader)
                        Text(rows[0].description).font(.footnote).foregroundStyle(t.textSecondary)
                        VStack(spacing: 0) {
                            ForEach(Array(rows.enumerated()), id: \.element.id) { i, p in
                                if i > 0 { Divider().overlay(t.separator) }
                                PlanRow(product: p, trialDays: store.trialDays[p.id], selected: p.id == (selected ?? store.products.first?.id)) { selected = p.id }
                            }
                        }
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .padding(.top, Space.xs)
                    }
                }
            }
        }
    }

    private var fineprint: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Payment is charged to your Apple Account. The plan renews each period until you cancel it in your Apple Account settings, at least 24 hours before it renews.")
                .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Space.lg) {
                Link("Terms of Use", destination: PassPlans.termsURL).accessibilityIdentifier("paywall-terms")
                Link("Privacy", destination: PassPlans.privacyURL).accessibilityIdentifier("paywall-privacy")
            }
            .font(.footnote.weight(.medium))
        }
    }
}

/// One product: period on the left, the price per period (most prominent) on the right, the trial under the period.
private struct PlanRow: View {
    let product: Product
    let trialDays: Int?
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var t

    private var period: String {
        switch product.subscription?.subscriptionPeriod.unit {
        case .year: String(localized: "Yearly")
        default: String(localized: "Monthly")
        }
    }
    private var per: String {
        switch product.subscription?.subscriptionPeriod.unit {
        case .year: String(localized: "per year")
        default: String(localized: "per month")
        }
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.md) {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? t.accentDeep : t.textTertiary).imageScale(.large)
                VStack(alignment: .leading, spacing: 2) {
                    Text(period).font(.body.weight(.medium))
                    if let d = trialDays {
                        Text("\(d)-day free trial").font(.footnote).foregroundStyle(t.greenText)
                    }
                }
                Spacer(minLength: Space.sm)
                VStack(alignment: .trailing, spacing: 2) {
                    Text(product.displayPrice).font(.title3.weight(.semibold))
                    Text(per).font(.footnote).foregroundStyle(t.textSecondary)
                }
            }
            .padding(.horizontal, Space.lg).padding(.vertical, Space.md)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).foregroundStyle(t.text)
        .accessibilityElement(children: .combine)
        .accessibilityValue(selected ? "selected" : "not selected")
        .accessibilityIdentifier("paywall-plan-\(product.id)")
    }
}

private struct Foot<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View { VStack(spacing: Space.md, content: content).padding(.top, Space.md) }
}
