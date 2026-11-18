import SwiftUI

struct Wordmark: View {
    @Environment(\.theme) private var t
    var body: some View {
        HStack(spacing: 8) {
            ZStack {
                RoundedRectangle(cornerRadius: 7).fill(t.accent)
                Text("b").font(.system(size: 20, weight: .heavy)).foregroundStyle(t.accentTextOn)
            }.frame(width: 30, height: 30)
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
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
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
