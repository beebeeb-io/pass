import SwiftUI

/// PI-08 / PI-08b: the password generator sheet. The password and its strength come from the crate
/// (generatePassword, passwordEntropy); this only holds the options.
struct GeneratorSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    let onUse: (String) -> Void
    @State private var length = 20.0
    @State private var lower = true
    @State private var upper = true
    @State private var digits = true
    @State private var symbols = true
    @State private var password = ""
    @State private var entropy = 0.0
    @State private var copied = false

    private var spec: GeneratorSpec {
        GeneratorSpec(length: UInt32(length), lowercase: lower, uppercase: upper, digits: digits, symbols: symbols)
    }
    private var strength: String { entropy >= 100 ? "Excellent" : entropy >= 75 ? "Strong" : entropy >= 50 ? "Fair" : "Weak" }

    var body: some View {
        VStack(spacing: 0) {
            // Own header row: the title is centred between Cancel and an equal-width spacer, and the content
            // starts below it (the inline nav bar of a detent sheet drew the title over the value field).
            ZStack {
                Text("Generate password").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.text)
                HStack {
                    Button("Cancel") { dismiss() }.foregroundStyle(t.textSecondary).accessibilityIdentifier("close-generator")
                    Spacer()
                }
            }
            .font(.system(size: 17)).padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 12)
            ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                Text(password).font(.system(size: 20, design: .monospaced)).lineLimit(3).minimumScaleFactor(0.7)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(14).textSelection(.enabled)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .accessibilityIdentifier("generated")
                Capsule().fill(t.field).frame(height: 4).overlay(alignment: .leading) {
                    GeometryReader { g in Capsule().fill(entropy >= 50 ? t.green : t.red).frame(width: g.size.width * min(1, entropy / 120)) }
                }
                HStack {
                    Label("\(strength) · \(Int(entropy)) bits", systemImage: "shield").font(.system(size: 14)).foregroundStyle(t.accentDeep)
                        .accessibilityIdentifier("strength")
                    Spacer()
                    Button { regenerate() } label: { Label("New", systemImage: "arrow.triangle.2.circlepath") }.accessibilityIdentifier("regenerate")
                    Button {
                        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: password]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
                        copied = true
                    } label: { Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") }.accessibilityIdentifier("copy-generated")
                }
                VStack(alignment: .leading, spacing: 4) {
                    HStack { Text("Length"); Spacer(); Text("\(Int(length))").font(.bbMono) }
                    Slider(value: $length, in: 8...40, step: 1).tint(t.accent).accessibilityIdentifier("length")
                }
                VStack(spacing: 0) {
                    Toggle("Uppercase (A–Z)", isOn: $upper).accessibilityIdentifier("opt-upper")
                    Divider().overlay(t.separator)
                    Toggle("Lowercase (a–z)", isOn: $lower).accessibilityIdentifier("opt-lower")
                    Divider().overlay(t.separator)
                    Toggle("Numbers (0–9)", isOn: $digits).accessibilityIdentifier("opt-digits")
                    Divider().overlay(t.separator)
                    Toggle("Symbols (!@#)", isOn: $symbols).accessibilityIdentifier("opt-symbols")
                }
                .padding(.horizontal, 14).padding(.vertical, 4)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }
            .padding(.horizontal, 16).padding(.bottom, 12)
            }
            PrimaryButton(title: "Use password", id: "use-password") { onUse(password); dismiss() }
                .padding(.horizontal, 16).padding(.bottom, 16)
        }
        .tint(t.accent).background(t.surface)
        .onAppear { regenerate() }
        .onChange(of: length) { _, _ in regenerate() }
        .onChange(of: lower) { _, _ in fix() }
        .onChange(of: upper) { _, _ in fix() }
        .onChange(of: digits) { _, _ in fix() }
        .onChange(of: symbols) { _, _ in fix() }
    }

    /// At least one class stays on.
    private func fix() {
        if !(lower || upper || digits || symbols) { lower = true }
        regenerate()
    }

    private func regenerate() {
        copied = false
        if let p = try? generatePassword(spec: spec) { password = p; entropy = (try? passwordEntropy(spec: spec)) ?? 0 }
    }
}
