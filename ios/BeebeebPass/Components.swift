import SwiftUI

struct Wordmark: View {
    @Environment(\.theme) private var t
    /// Icon size; the text follows the board's BBProductLockup proportions (52 pt reference).
    var size: CGFloat = 34
    var body: some View {
        HStack(spacing: size * 14 / 52) {
            Image("PassLogo").resizable().interpolation(.high).frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: size * 0.2)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: size * 4 / 52) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent))
                    .font(.headline.weight(.bold))
                Text("PASS").font(.system(.caption2, design: .monospaced).weight(.medium)).tracking(1.6)
                    .foregroundStyle(t.textTertiary)
            }
        }
    }
}

struct BBField<Trailing: View>: View {
    @Environment(\.theme) private var t
    let label: String
    let icon: String
    @Binding var text: String
    var secure = false
    var reveal = false
    var id: String
    var onSubmit: () -> Void = {}
    var labelId: String? = nil
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                .accessibilityIdentifier(labelId ?? "\(id)-label")
            HStack(spacing: 10) {
                if !icon.isEmpty { Image(systemName: icon).foregroundStyle(t.textTertiary).frame(width: 18) }
                Group {
                    if secure && !reveal { SecureField("", text: $text) } else { TextField("", text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .accessibilityIdentifier(id)
                .submitLabel(.go).onSubmit(onSubmit)
                trailing()
            }
            .font(.body)
            .padding(.horizontal, 14).frame(minHeight: 46)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

struct PrimaryButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var isEnabled
    let title: String
    var systemImage: String? = nil
    /// Degrees applied to the `systemImage` glyph only (the frames' tilted key).
    var imageRotation: Double = 0
    var busy = false
    var id: String
    let action: () -> Void
    private var button: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView()
                } else if let systemImage {
                    HStack(spacing: 8) {
                        Image(systemName: systemImage).rotationEffect(.degrees(imageRotation)).accessibilityHidden(true)
                        Text(title)
                    }.font(.headline)
                } else {
                    Text(title).font(.headline)
                }
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.glassProminent).controlSize(.large).tint(t.accent)
        .disabled(busy).accessibilityIdentifier(id)
    }
    var body: some View {
        // Accent ink only while enabled. Disabled keeps the system's dimmed glass fill; the label is the
        // adaptive primary ink at reduced strength (the system's own disabled label is under 3:1 on that fill).
        if isEnabled { button.foregroundStyle(t.accentTextOn) } else { button.foregroundStyle(Color.primary.opacity(0.6)) }
    }
}

/// Secondary action: system glass button.
struct GlassButton: View {
    let title: String
    var systemImage: String? = nil
    var role: ButtonRole? = nil
    var id: String
    let action: () -> Void
    var body: some View {
        Button(role: role, action: action) {
            Group {
                if let systemImage { Label(title, systemImage: systemImage) } else { Text(title) }
            }
            .font(.headline).frame(maxWidth: .infinity)
        }
        .buttonStyle(.glass).controlSize(.large).accessibilityIdentifier(id)
    }
}

/// Content-only progress line of the step flows ("2 of 6  Name"), no back button.
struct StepProgress: View {
    @Environment(\.theme) private var t
    let step: Int
    let total: Int
    let name: String
    @Environment(\.dynamicTypeSize) private var typeSize
    private var segments: some View {
        ForEach(1...max(total, 1), id: \.self) { i in
            Capsule().fill(i <= step ? t.text : t.cardBorder).frame(height: 2).frame(maxWidth: .infinity)
        }
    }
    private var label: some View {
        Text("\(step) of \(total)  \(name)").font(.system(.caption, design: .monospaced))
            .foregroundStyle(t.textTertiary)
    }
    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 4) { segments }
                    label.fixedSize(horizontal: false, vertical: true)
                }
            } else {
                HStack(spacing: 4) {
                    segments
                    label.fixedSize().padding(.leading, 6)
                }
            }
        }
        .accessibilityElement(children: .ignore).accessibilityLabel("Step \(step) of \(total), \(name)")
    }
}

struct ErrorLine: View {
    @Environment(\.theme) private var t
    let text: String?
    var body: some View {
        if let text {
            Label(text, systemImage: "exclamationmark.circle").font(.subheadline).foregroundStyle(t.redText)
                .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("error")
        }
    }
}
