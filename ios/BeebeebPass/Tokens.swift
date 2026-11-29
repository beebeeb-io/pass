import SwiftUI

// Design tokens ported from desktop/src/tokens.rs (the Pass board). Same oklch values, light and dark.

extension Color {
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

struct Theme {
    let dark: Bool
    let bg, surface, card, cardBorder, field: Color
    let text, textSecondary, textTertiary, textQuaternary: Color
    let separator, separatorStrong, tile, badge, selection: Color
    let accent, accentDeep, accentTextOn, red, redText, green: Color

    static func make(dark: Bool) -> Theme {
        // Surfaces and text are system semantic colours; only amber, red and green are brand.
        let amber = Color.oklch(0.82, 0.17, 84)
        let on = Color.oklch(0.22, 0.01, 70)
        return Theme(dark: dark, bg: Color(.systemGroupedBackground), surface: Color(.systemBackground),
                     card: Color(.secondarySystemGroupedBackground), cardBorder: Color(.separator),
                     field: Color(.tertiarySystemFill),
                     text: Color(.label),
                     // The board's ink scale (desktop/src/tokens.rs). Text tokens reach 4.5:1 on bg, surface and card, light and dark
                     // (ratios in board/evidence/pass-ios-launch/24/results.md). Dark tertiary is lifted from the board's 0.62 to 0.68
                     // so it also holds on the elevated sheet card (#2C2C2E).
                     textSecondary: dark ? .oklch(0.78, 0.008, 82) : .oklch(0.38, 0.010, 72),
                     textTertiary: dark ? .oklch(0.68, 0.008, 80) : .oklch(0.52, 0.010, 78),
                     textQuaternary: dark ? .oklch(0.62, 0.008, 78) : .oklch(0.54, 0.008, 80),
                     separator: Color(.separator), separatorStrong: Color(.opaqueSeparator),
                     tile: Color(.quaternarySystemFill), badge: Color(.tertiarySystemFill),
                     selection: Color(.secondarySystemFill),
                     accent: amber, accentDeep: dark ? .oklch(0.76, 0.15, 72) : .oklch(0.52, 0.14, 72),
                     accentTextOn: on,
                     // Light red is the board's --color-red (fills: Continue on PI-A58, Delete passkey on PI-18). Red text reads redText.
                     red: dark ? .oklch(0.65, 0.21, 25) : .oklch(0.62, 0.21, 25),
                     redText: dark ? .oklch(0.70, 0.19, 25) : .oklch(0.48, 0.19, 25),
                     green: dark ? .oklch(0.72, 0.16, 155) : .oklch(0.55, 0.15, 155))
    }
}

private struct ThemeKey: EnvironmentKey { static let defaultValue = Theme.make(dark: false) }
extension EnvironmentValues { var theme: Theme { get { self[ThemeKey.self] } set { self[ThemeKey.self] = newValue } } }

/// Injects the theme for the current colour scheme.
struct Themed<Content: View>: View {
    @Environment(\.colorScheme) private var scheme
    @ViewBuilder var content: () -> Content
    var body: some View {
        let t = Theme.make(dark: scheme == .dark)
        content().environment(\.theme, t).tint(t.text)   // text buttons are ink; amber stays on fills and icons (explicit .tint(t.accent))
    }
}

enum Space { static let xs: CGFloat = 4, sm: CGFloat = 8, md: CGFloat = 12, lg: CGFloat = 18, xl: CGFloat = 24, xxl: CGFloat = 36 }
enum Radius { static let sm: CGFloat = 4, md: CGFloat = 6, control: CGFloat = 7, lg: CGFloat = 10, xl: CGFloat = 14 }

extension Font {
    static let bbMono = Font.body.monospaced()
}
