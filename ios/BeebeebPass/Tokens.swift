import SwiftUI

// Design tokens ported from desktop/src/tokens.rs (the Pass board). Same oklch values, light and dark.

extension Color {
    /// An opaque light/dark colour. Fills that carry text are opaque, so the text sits on a token and not on a blur.
    static func solid(light: UInt32, dark: UInt32) -> Color {
        func ui(_ v: UInt32) -> UIColor { UIColor(red: CGFloat((v >> 16) & 255) / 255, green: CGFloat((v >> 8) & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: 1) }
        return Color(UIColor { $0.userInterfaceStyle == .dark ? ui(dark) : ui(light) })
    }
    /// oklch(l, c, h°) to sRGB, alpha optional.
    static func oklch(_ l: Double, _ c: Double, _ h: Double, _ a: Double = 1) -> Color {
        let hr = h * .pi / 180
        let la = c * cos(hr), lb = c * sin(hr)
        let l_ = l + 0.3963377774 * la + 0.2158037573 * lb
        let m_ = l - 0.1055613458 * la - 0.0638541728 * lb
        let s_ = l - 0.0894841775 * la - 1.2914855480 * lb
        let (ll, mm, ss) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_)
        let r = 4.0767416621 * ll - 3.3077115913 * mm + 0.2309699292 * ss
        let g = -1.2684380046 * ll + 2.6097574011 * mm - 0.3413193965 * ss
        let b = -0.0041960863 * ll - 0.7034186147 * mm + 1.7076147010 * ss
        func enc(_ x: Double) -> Double {
            let v = min(max(x, 0), 1)
            return v <= 0.0031308 ? 12.92 * v : 1.055 * pow(v, 1 / 2.4) - 0.055
        }
        return Color(.sRGB, red: enc(r), green: enc(g), blue: enc(b), opacity: a)
    }
}

extension Color {
    /// 0xRRGGBB, sRGB.
    init(hex: UInt32) {
        self.init(.sRGB, red: Double((hex >> 16) & 255) / 255, green: Double((hex >> 8) & 255) / 255, blue: Double(hex & 255) / 255)
    }
}

struct Theme {
    let dark: Bool
    let bg, surface, card, cardBorder, field: Color
    let text, textSecondary, textTertiary, textQuaternary: Color
    let separator, separatorStrong, tile, badge, selection: Color
    let accent, accentDeep, accentTextOn, red, redFill, redText, green, greenText: Color
    /// Opaque tints of amber, green and red on a card: pills and tiles that carry text sit on these, not on a translucent fill.
    let accentTint, greenTint, redTint: Color

    /// Accent for a disabled primary button (PI-K50), the error banner tint and the wrong-word outline (PI-K51).
    var accentDim: Color { dark ? Color(hex: 0x846204) : Color(hex: 0xf6d677) }
    var errorTint: Color { dark ? Color(hex: 0x2c1410) : Color(hex: 0xf4ddda) }
    var errorOutline: Color { dark ? Color(hex: 0xf54748) : Color(hex: 0xea3c3f) }

    static func make(dark: Bool) -> Theme {
        // Surfaces and text are system semantic colours; only amber, red and green are brand.
        let amber = Color.oklch(0.82, 0.17, 84)
        let on = Color.oklch(0.22, 0.01, 70)
        return Theme(dark: dark, bg: Color(.systemGroupedBackground), surface: Color(.systemBackground),
                     card: Color(.secondarySystemGroupedBackground), cardBorder: Color(.separator),
                     field: .solid(light: 0xE1E1E6, dark: 0x2C2C2E),
                     text: Color(.label),
                     // The board's ink scale (desktop/src/tokens.rs). Text tokens reach 4.5:1 on bg, surface and card, light and dark
                     // (contrast ratios checked). Dark tertiary is lifted from the board's 0.62 to 0.68
                     // so it also holds on the elevated sheet card (#2C2C2E).
                     textSecondary: dark ? .oklch(0.78, 0.008, 82) : .oklch(0.38, 0.010, 72),
                     textTertiary: dark ? .oklch(0.68, 0.008, 80) : .oklch(0.52, 0.010, 78),
                     textQuaternary: dark ? .oklch(0.62, 0.008, 78) : .oklch(0.54, 0.008, 80),
                     separator: Color(.separator), separatorStrong: Color(.opaqueSeparator),
                     tile: .solid(light: 0xEDEDF0, dark: 0x252527), badge: .solid(light: 0xE6E6EA, dark: 0x343436),
                     selection: .solid(light: 0xE9E9EC, dark: 0x3A3A3C),
                     accent: amber, accentDeep: dark ? .oklch(0.76, 0.15, 72) : .oklch(0.52, 0.14, 72),
                     accentTextOn: on,
                     // Light red is the board's --color-red (strokes, dots, icons). Red words read redText, a red button is redFill.
                     red: dark ? .oklch(0.58, 0.21, 25) : .oklch(0.58, 0.21, 25),
                     // Under white words (delete, remove): 5.4:1.
                     redFill: .oklch(0.55, 0.20, 25),
                     redText: dark ? .oklch(0.71, 0.19, 25) : .oklch(0.48, 0.19, 25),
                     green: dark ? .oklch(0.72, 0.16, 155) : .oklch(0.55, 0.15, 155),
                     greenText: dark ? .oklch(0.72, 0.16, 155) : .oklch(0.48, 0.13, 155),
                     accentTint: .solid(light: 0xFCEBB8, dark: 0x594814), greenTint: .solid(light: 0xD6ECE3, dark: 0x20372B),
                     redTint: .solid(light: 0xF9DDDA, dark: 0x4A2422))
    }
}

private struct ThemeKey: EnvironmentKey { static let defaultValue = Theme.make(dark: false) }
extension EnvironmentValues { var theme: Theme { get { self[ThemeKey.self] } set { self[ThemeKey.self] = newValue } } }

/// List section header and footer text: system grey is 3.29:1 on the grouped background, so it reads textSecondary.
private struct SectionTextStyle: ViewModifier {
    @Environment(\.theme) private var t
    func body(content: Content) -> some View { content.foregroundStyle(t.textSecondary) }
}
extension View { func sectionText() -> some View { modifier(SectionTextStyle()) } }

/// Injects the theme for the current colour scheme.
struct Themed<Content: View>: View {
    @Environment(\.colorScheme) private var scheme
    @ViewBuilder var content: () -> Content
    var body: some View {
        let t = Theme.make(dark: scheme == .dark)
        content().environment(\.theme, t).tint(t.text).toggleStyle(BBSwitchStyle())   // text buttons are ink; amber stays on fills and icons (explicit .tint(t.accent))
    }
}

enum Space { static let xs: CGFloat = 4, sm: CGFloat = 8, md: CGFloat = 12, lg: CGFloat = 18, xl: CGFloat = 24, xxl: CGFloat = 36 }
enum Radius { static let sm: CGFloat = 4, md: CGFloat = 6, control: CGFloat = 7, lg: CGFloat = 10, xl: CGFloat = 14, main: CGFloat = 10 }

extension Font {
    static let bbMono = Font.body.monospaced()
}
