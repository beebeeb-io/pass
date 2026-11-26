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
    let accent, accentDeep, accentTextOn, red, redText, green: Color

    /// Accent for a disabled primary button (PI-K50), the error banner tint and the wrong-word outline (PI-K51).
    var accentDim: Color { dark ? Color(hex: 0x846204) : Color(hex: 0xf6d677) }
    var errorTint: Color { dark ? Color(hex: 0x2c1410) : Color(hex: 0xf4ddda) }
    var errorOutline: Color { dark ? Color(hex: 0xf54748) : Color(hex: 0xea3c3f) }

    static func make(dark: Bool) -> Theme {
        let amber = Color.oklch(0.82, 0.17, 84)
        let redFill = Color.oklch(0.55, 0.2, 25)
        if dark {
            let paper = Color.oklch(0.16, 0.010, 70), paper2 = Color.oklch(0.20, 0.012, 72)
            let paper3 = Color.oklch(0.24, 0.014, 74)
            let inkL = (0.92, 0.006, 85.0)
            func ink(_ a: Double) -> Color { .oklch(inkL.0, inkL.1, inkL.2, a) }
            return Theme(dark: true, bg: paper2, surface: paper, card: paper2,
                         cardBorder: .oklch(0.30, 0.012, 72), field: paper3,
                         text: ink(1), textSecondary: .oklch(0.78, 0.008, 82),
                         textTertiary: .oklch(0.62, 0.008, 80), textQuaternary: .oklch(0.48, 0.008, 78),
                         separator: ink(0.12), separatorStrong: .oklch(0.36, 0.014, 74),
                         tile: ink(0.07), badge: ink(0.12), selection: ink(0.09),
                         accent: amber, accentDeep: .oklch(0.76, 0.15, 72), accentTextOn: .oklch(0.22, 0.01, 70),
                         red: .oklch(0.65, 0.21, 25), redText: .oklch(0.70, 0.19, 25), green: .oklch(0.72, 0.16, 155))
        }
        let paper = Color.oklch(0.985, 0.004, 85), paper2 = Color.oklch(0.968, 0.006, 85)
        func ink(_ a: Double) -> Color { .oklch(0.18, 0.010, 70, a) }
        _ = redFill
        return Theme(dark: false, bg: paper2, surface: paper2, card: .oklch(0.99475, 0.0014, 85),
                     cardBorder: .oklch(0.90, 0.008, 82), field: .oklch(0.9596, 0.0066, 84.1),
                     text: ink(1), textSecondary: .oklch(0.38, 0.010, 72),
                     textTertiary: .oklch(0.52, 0.010, 78), textQuaternary: .oklch(0.68, 0.008, 80),
                     separator: ink(0.09), separatorStrong: .oklch(0.85, 0.010, 80),
                     tile: ink(0.07), badge: ink(0.12), selection: ink(0.09),
                     accent: amber, accentDeep: .oklch(0.52, 0.14, 72), accentTextOn: .oklch(0.22, 0.01, 70),
                     red: .oklch(0.55, 0.2, 25), redText: .oklch(0.48, 0.19, 25), green: .oklch(0.55, 0.15, 155))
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
        content().environment(\.theme, t).background(t.surface.ignoresSafeArea()).foregroundStyle(t.text)
    }
}

enum Space { static let xs: CGFloat = 4, sm: CGFloat = 8, md: CGFloat = 12, lg: CGFloat = 18, xl: CGFloat = 24, xxl: CGFloat = 36 }
enum Radius { static let sm: CGFloat = 4, md: CGFloat = 6, control: CGFloat = 7, lg: CGFloat = 10, xl: CGFloat = 14 }

extension Font {
    static let bbMono = Font.system(size: 15, design: .monospaced)
}
