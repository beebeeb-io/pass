import SwiftUI

// The vault and item styling of the 1Password-style layer (board/briefs/pass-1pw/): vault colours and icons, the vault
// badge (P1W-02), the item monogram and the rounded card (P1W-01). The only new tokens of the epic live here; the
// frames' hex values map to Theme tokens (card, cardBorder, textSecondary).

extension Radius { static let card: CGFloat = 20 }

/// The 8 shared vault colours, `--vault-1`..`--vault-8` of repos/pass ui/styles/base.css (light and dark oklch, 4.5:1),
/// so a colour picked here shows the same on web and desktop. The raw value is the key stored in the vault meta.
enum VaultColor: String, CaseIterable, Identifiable {
    case vault1 = "vault-1", vault2 = "vault-2", vault3 = "vault-3", vault4 = "vault-4"
    case vault5 = "vault-5", vault6 = "vault-6", vault7 = "vault-7", vault8 = "vault-8"
    var id: String { rawValue }

    /// (lightness, chroma, hue) of the light and the dark token.
    private var lch: (light: (Double, Double, Double), dark: (Double, Double, Double)) {
        switch self {
        case .vault1: return ((0.50, 0.17, 255), (0.74, 0.14, 255))
        case .vault2: return ((0.48, 0.15, 200), (0.74, 0.12, 200))
        case .vault3: return ((0.50, 0.14, 150), (0.74, 0.15, 150))
        case .vault4: return ((0.50, 0.13, 125), (0.74, 0.14, 125))
        case .vault5: return ((0.52, 0.14, 60), (0.76, 0.14, 60))
        case .vault6: return ((0.52, 0.19, 25), (0.74, 0.16, 25))
        case .vault7: return ((0.50, 0.20, 345), (0.74, 0.17, 345))
        case .vault8: return ((0.50, 0.19, 300), (0.74, 0.15, 300))
        }
    }

    /// The token itself: icon strokes and monogram letters.
    func fg(_ t: Theme) -> Color {
        let v = t.dark ? lch.dark : lch.light
        return .oklch(v.0, v.1, v.2)
    }

    /// The opaque tile under `fg`: a deep shade of the hue in dark (P1W-02's #3b2a17 family), a pale one in light.
    func tint(_ t: Theme) -> Color {
        let h = lch.dark.2
        return t.dark ? .oklch(0.29, min(lch.dark.1 * 0.32, 0.05), h) : .oklch(0.94, min(lch.light.1 * 0.25, 0.04), h)
    }

    /// Web's colorOf: an unknown or empty key reads as vault-1.
    static func of(_ v: VaultInfo) -> VaultColor { of(key: v.color) }
    static func of(key: String?) -> VaultColor { key.flatMap(VaultColor.init(rawValue:)) ?? .vault1 }
}

/// Vault icon keys: web's VAULT_ICONS (ui/src/app/vaults.ts) plus home, work, heart, shield and activity for the frame's
/// icons. Other clients show the five extra keys as their default "vault" icon until they add them.
enum VaultIcon: String, CaseIterable, Identifiable {
    case vault, lock, key, card, identity, note, all, login, home, work, heart, shield, activity
    var id: String { rawValue }

    /// The SF Symbol drawn for the key.
    var symbol: String {
        switch self {
        case .vault: return "lock.rectangle.stack"
        case .lock: return "lock"
        case .key: return "key"
        case .card: return "creditcard"
        case .identity: return "person.text.rectangle"
        case .note: return "note.text"
        case .all: return "square.stack"
        case .login: return "person.badge.key"
        case .home: return "house"
        case .work: return "building.2"
        case .heart: return "heart"
        case .shield: return "shield"
        case .activity: return "waveform.path.ecg"
        }
    }

    /// Web's iconOf: an unknown or empty key reads as vault.
    static func of(_ v: VaultInfo) -> VaultIcon { of(key: v.icon) }
    static func of(key: String?) -> VaultIcon { key.flatMap(VaultIcon.init(rawValue:)) ?? .vault }
}

/// P1W-02: the rounded icon tile of a vault, its icon in the vault colour on that colour's tint. Decorative: the row
/// beside it carries the vault name.
struct VaultBadge: View {
    @Environment(\.theme) private var t
    let vault: VaultInfo
    var size: CGFloat = 44
    init(vault: VaultInfo, size: CGFloat = 44) { self.vault = vault; self.size = size }
    var body: some View {
        let c = VaultColor.of(vault)
        Image(systemName: VaultIcon.of(vault).symbol)
            .resizable().scaledToFit().fontWeight(.medium)
            .foregroundStyle(c.fg(t))
            .frame(width: size * 0.5, height: size * 0.5)
            .frame(width: size, height: size)
            .background(c.tint(t), in: RoundedRectangle(cornerRadius: size * 13 / 44, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// P1W-01: an item's two-letter tile. The colour is a stable hash of the item's first host (else its title) over the 8
/// vault colours, so an item keeps its colour across launches and devices.
struct ItemMonogram: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 40
    let row: VaultItem
    init(row: VaultItem) { self.row = row }
    var body: some View {
        let c = Self.color(row)
        Text(verbatim: Self.letters(row.item.title))
            .font(.subheadline.weight(.semibold)).foregroundStyle(c.fg(t))
            .lineLimit(1).minimumScaleFactor(0.6)
            .frame(width: side, height: side)
            .background(c.tint(t), in: RoundedRectangle(cornerRadius: side * 11 / 40, style: .continuous))
            .accessibilityHidden(true)
    }

    /// Two letters: the first letters of the first two words ("nl.pandora.net" NP), or the first letter and an inner
    /// capital of a single word ("GitLab" GL), else its first two letters.
    static func letters(_ title: String) -> String {
        let words = title.split { !$0.isLetter && !$0.isNumber }.map(String.init)
        guard let first = words.first, let a = first.first else { return "?" }
        if words.count > 1, let b = words[1].first { return (String(a) + String(b)).uppercased() }
        if let cap = first.dropFirst().first(where: \.isUppercase) { return (String(a) + String(cap)).uppercased() }
        return String(first.prefix(2)).uppercased()
    }

    /// The first URL's host without "www.", lowercased; nil when the item has no URL.
    static func host(_ item: PassItem) -> String? {
        guard let raw = item.urls.first?.trimmingCharacters(in: .whitespaces), !raw.isEmpty else { return nil }
        let h = URL(string: raw)?.host ?? URL(string: "https://" + raw)?.host ?? raw
        let l = h.lowercased()
        return l.hasPrefix("www.") ? String(l.dropFirst(4)) : l
    }

    /// FNV-1a over the host (else the lowercased title): Swift's hashValue changes per launch, this does not.
    static func color(_ row: VaultItem) -> VaultColor {
        let key = host(row.item) ?? row.item.title.lowercased()
        var h: UInt32 = 2_166_136_261
        for b in key.utf8 { h = (h ^ UInt32(b)) &* 16_777_619 }
        return VaultColor.allCases[Int(h % UInt32(VaultColor.allCases.count))]
    }
}

/// The P1W card: card fill, a cardBorder hairline, `Radius.card` corners, and an optional header (icon and title).
/// The rows inside draw their own separators.
struct PassCard<Content: View>: View {
    @Environment(\.theme) private var t
    let title: Text?
    let systemImage: String?
    let iconTint: Color?
    @ViewBuilder let content: () -> Content

    init(_ title: LocalizedStringKey? = nil, systemImage: String? = nil, iconTint: Color? = nil, @ViewBuilder content: @escaping () -> Content) {
        self.title = title.map { Text($0) }
        self.systemImage = systemImage; self.iconTint = iconTint; self.content = content
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            if let title {
                HStack(spacing: 10) {
                    if let systemImage {
                        Image(systemName: systemImage).font(.subheadline.weight(.semibold))
                            .foregroundStyle(iconTint ?? t.accent).accessibilityHidden(true)
                    }
                    title.font(.subheadline.weight(.semibold)).foregroundStyle(t.text)
                }
                .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 10)
                .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
                Rectangle().fill(t.cardBorder).frame(height: 1).accessibilityHidden(true)
            }
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(t.card, in: shape)
        .clipShape(shape)
        .overlay(shape.strokeBorder(t.cardBorder, lineWidth: 1))
    }
}
