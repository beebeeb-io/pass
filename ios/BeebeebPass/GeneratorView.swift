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
    private var strength: String {
        entropy >= 100 ? String(localized: "Very strong", comment: "Password strength")
            : entropy >= 75 ? String(localized: "Strong", comment: "Password strength")
            : entropy >= 50 ? String(localized: "Fair", comment: "Password strength")
            : String(localized: "Weak", comment: "Password strength")
    }
    private var lit: Int { entropy >= 100 ? 4 : entropy >= 75 ? 3 : entropy >= 50 ? 2 : 1 }

    private func copy() {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: password]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = true
    }

    private var passwordField: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Generated password").font(.subheadline).foregroundStyle(t.textSecondary)
            AdaptiveStack(spacing: Space.md) {
                Text(password).font(.body.monospaced()).fitLines(2).minimumScaleFactor(0.7)
                    .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                    .accessibilityIdentifier("generated")
                HStack(spacing: Space.md) {
                    Button { copy() } label: { Image(systemName: copied ? "checkmark" : "doc.on.doc").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                        .foregroundStyle(t.textSecondary).padding(.horizontal, -12)   // 44 pt to tap, the frame's width to lay out
                        .hoverEffect(.highlight).accessibilityLabel("Copy password").accessibilityIdentifier("copy-field")
                    Button { regenerate() } label: {
                        Label("New", systemImage: "arrow.triangle.2.circlepath").font(.footnote.weight(.medium))
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(t.badge, in: Capsule())
                            .frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .foregroundStyle(t.text).hoverEffect(.highlight).accessibilityLabel("New password").accessibilityIdentifier("regenerate")
                }
            }
            .padding(.horizontal, 14).frame(minHeight: 46)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            AdaptiveStack(spacing: Space.sm) {
                HStack(spacing: 6) {
                    ForEach(1...4, id: \.self) { i in Capsule().fill(i <= lit ? (entropy >= 50 ? t.green : t.red) : t.cardBorder).frame(height: 3) }
                }
                Text("\(strength) · \(Int(entropy)) bits", comment: "Password strength, then its entropy in bits").font(.footnote).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true).layoutPriority(1)
                    .accessibilityIdentifier("strength")
            }
        }
    }

    private func outlined(_ title: LocalizedStringKey, _ icon: String, _ id: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon).font(.body.weight(.semibold)).foregroundStyle(t.text)
                .frame(maxWidth: .infinity, minHeight: 44)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
        }
        .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier(id)
    }

    private func toggleRow(_ title: LocalizedStringKey, _ sample: String, _ on: Binding<Bool>, _ id: String) -> some View {
        Toggle(isOn: on) {
            HStack {
                Text(title)
                Spacer()
                Text(verbatim: sample).font(.footnote.monospaced()).foregroundStyle(t.textSecondary)
            }
        }
        .accessibilityIdentifier(id)
        .padding(.horizontal, 16).padding(.vertical, 0).frame(minHeight: 44)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.sm) {
                    passwordField
                    VStack(alignment: .leading, spacing: Space.xs) {
                        HStack { Text("Length").font(.body); Spacer(); Text(verbatim: "\(Int(length))").font(.callout.monospaced()) }
                        Slider(value: $length, in: 8...40, step: 1).tint(t.text)
                        HStack { Text(verbatim: "8"); Spacer(); Text(verbatim: "40") }.font(.footnote.monospaced()).foregroundStyle(t.textSecondary)
                    }
                    // The whole block is one adjustable element for VoiceOver: "Length, 20 characters".
                    .accessibilityRepresentation {
                        Slider(value: $length, in: 8...40, step: 1) { Text("Length") }
                            .accessibilityValue(Text("^[\(Int(length)) character](inflect: true)", comment: "VoiceOver: the chosen password length"))
                            .accessibilityIdentifier("length")
                    }
                    VStack(spacing: 0) {
                        toggleRow("Uppercase", "A-Z", $upper, "opt-upper")
                        Divider().padding(.leading, 16)
                        toggleRow("Lowercase", "a-z", $lower, "opt-lower")
                        Divider().padding(.leading, 16)
                        toggleRow("Numbers", "0-9", $digits, "opt-digits")
                        Divider().padding(.leading, 16)
                        toggleRow("Symbols", "!@#$", $symbols, "opt-symbols")
                    }
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    if copied {
                        Label("Copied", systemImage: "checkmark").font(.footnote.weight(.medium))
                            .padding(.horizontal, 14).padding(.vertical, 4)
                            .background(.regularMaterial, in: Capsule())
                            .frame(maxWidth: .infinity).accessibilityIdentifier("copied-toast")
                            .transition(.opacity)
                    }
                    AdaptiveStack(spacing: Space.md) {
                        outlined("Regenerate", "arrow.triangle.2.circlepath", "regenerate-button") { regenerate() }
                        outlined(copied ? "Copied" : "Copy", copied ? "checkmark" : "doc.on.doc", "copy-generated") { copy() }
                    }
                }
                .padding(.horizontal, 16).padding(.top, Space.sm).padding(.bottom, Space.lg)
            }
            .background(t.bg)
            .animation(.default, value: copied)
            .navigationTitle("Generate password").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.foregroundStyle(t.text).keyboardShortcut(.cancelAction).accessibilityIdentifier("close-generator") } }
            .safeAreaInset(edge: .bottom) {
                PrimaryButton(title: String(localized: "Use this password"), id: "use-password") { onUse(password); dismiss() }
                    .keyboardShortcut("s").padding(.horizontal, 16).padding(.vertical, 8).background(t.bg)
            }
        }
        .tint(t.accent).toggleStyle(BBSwitchStyle())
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
