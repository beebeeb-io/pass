import SwiftUI

struct Wordmark: View {
    @Environment(\.theme) private var t
    var body: some View {
        HStack(spacing: 8) {
            Image("PassLogo").resizable().interpolation(.high).frame(width: 34, height: 34)
                .clipShape(RoundedRectangle(cornerRadius: 7)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent))
                    .font(.system(size: 18, weight: .bold))
                Text("PASS").font(.system(size: 8, weight: .medium, design: .monospaced)).tracking(1.6)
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
