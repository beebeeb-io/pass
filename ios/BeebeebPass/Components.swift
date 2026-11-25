import SwiftUI

struct Wordmark: View {
    @Environment(\.theme) private var t
    /// Icon size; the text follows the board's BBProductLockup proportions (52 pt reference).
    var size: CGFloat = 34
    var body: some View {
        let word = size * 34 / 52
        let label = max(size * 12 / 52, 9)
        HStack(spacing: size * 14 / 52) {
            Image("PassLogo").resizable().interpolation(.high).frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: size * 0.2)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: size * 4 / 52) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent))
                    .font(.system(size: word, weight: .bold)).tracking(-size * 2 / 72)
                Text("PASS").font(.system(size: label, weight: .medium, design: .monospaced)).tracking(label * 0.18)
                    .foregroundStyle(t.textSecondary)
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
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                .accessibilityIdentifier(labelId ?? "\(id)-label")
            HStack(spacing: 10) {
                Image(systemName: icon).foregroundStyle(t.textTertiary).frame(width: 18)
                Group {
                    if secure && !reveal { SecureField("", text: $text) } else { TextField("", text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .accessibilityIdentifier(id)
                .submitLabel(.go).onSubmit(onSubmit)
                trailing()
            }
            .font(.system(size: 17))
            .padding(.horizontal, 14).frame(height: 46)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

struct PrimaryButton: View {
    @Environment(\.theme) private var t
    let title: String
    var busy = false
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy { ProgressView().tint(t.accentTextOn) } else { Text(title).font(.system(size: 17, weight: .semibold)) }
            }
            .frame(maxWidth: .infinity).frame(height: 50)
            .foregroundStyle(t.accentTextOn)
            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl))
        }
        .disabled(busy).accessibilityIdentifier(id)
    }
}

struct ErrorLine: View {
    @Environment(\.theme) private var t
    let text: String?
    var body: some View {
        if let text {
            Label(text, systemImage: "exclamationmark.circle").font(.system(size: 14)).foregroundStyle(t.redText)
                .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("error")
        }
    }
}

/// PI-A31..A43 header: back chevron, six-segment progress and "n of 6".
struct StepHeader: View {
    @Environment(\.theme) private var t
    let step: Int
    let name: String
    let back: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Button(action: back) { Label("Back", systemImage: "chevron.left").font(.system(size: 17)) }
                .foregroundStyle(t.text).accessibilityIdentifier("signup-back")
            HStack(spacing: 4) {
                ForEach(1...6, id: \.self) { i in
                    Capsule().fill(i <= step ? t.text : t.cardBorder).frame(height: 2)
                }
                Text("\(step) of 6  \(name)").font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.textTertiary).fixedSize().padding(.leading, 6)
            }
        }
    }
}
