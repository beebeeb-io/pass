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
                // The brand name is not translated.
                (Text(verbatim: "beebeeb").foregroundStyle(t.text) + Text(verbatim: ".io").foregroundStyle(t.accent))
                    .font(.headline.weight(.bold))
                Text(verbatim: "PASS").font(.system(.caption2, design: .monospaced).weight(.medium)).tracking(1.6)
                    .foregroundStyle(t.textTertiary)
            }
        }
        .accessibilityElement(children: .ignore).accessibilityLabel(Text(verbatim: "Pass"))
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
                if !icon.isEmpty { Image(systemName: icon).foregroundStyle(t.textTertiary).frame(width: 18).accessibilityHidden(true) }
                Group {
                    if secure && !reveal { SecureField("", text: $text) } else { TextField("", text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .accessibilityLabel(label)   // the field has no placeholder; the line above it names it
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
        .disabled(busy).accessibilityLabel(title).accessibilityIdentifier(id)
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

/// One line (or `lines`) at the standard text sizes, as the frames show; at the accessibility sizes the text wraps
/// instead of being cut.
private struct FitLines: ViewModifier {
    @Environment(\.dynamicTypeSize) private var typeSize
    let lines: Int
    func body(content: Content) -> some View { content.lineLimit(typeSize.isAccessibilitySize ? nil : lines) }
}

extension View {
    func fitLines(_ lines: Int = 1) -> some View { modifier(FitLines(lines: lines)) }
}

/// A row at the standard text sizes, a leading-aligned column at the accessibility sizes, so its parts are not
/// squeezed or cut at Accessibility XL and above.
struct AdaptiveStack<Content: View>: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    var alignment: VerticalAlignment = .center
    var spacing: CGFloat? = nil
    @ViewBuilder var content: () -> Content
    var body: some View {
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: spacing, content: content)
        } else {
            HStack(alignment: alignment, spacing: spacing, content: content)
        }
    }
}

/// An icon-only button: 44 pt to tap and for VoiceOver, with a spoken label. At the standard text sizes it takes the
/// glyph's room in the layout (22 pt), so rows keep the frames' spacing.
struct IconButton: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    let systemName: String
    let label: Text
    var id: String? = nil
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: systemName).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.borderless).padding(typeSize.isAccessibilitySize ? 0 : -11)
        .accessibilityLabel(label).accessibilityIdentifier(id ?? "")
    }
}

extension View {
    /// Inset-grouped list on the opaque app surface (rows on the card colour), no system material behind the text.
    func bbList(_ t: Theme) -> some View {
        self.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(t.bg)
    }
    /// A sheet on the opaque theme surface instead of Liquid Glass.
    func bbSheet(_ t: Theme) -> some View { self.presentationBackground(t.bg) }
}

/// A small key badge on a list row of an item that has a passkey (`PassItem.hasPasskey`); nothing for any other item. A static
/// view of one Bool: no observation, so the lists render as before.
struct PasskeyBadge: View {
    @Environment(\.theme) private var t
    private let on: Bool
    init(_ on: Bool) { self.on = on }
    var body: some View {
        if on {
            Image(systemName: "person.badge.key").font(.footnote).foregroundStyle(t.accentDeep)
                .accessibilityLabel(Text("Has a passkey", comment: "VoiceOver: badge on a list row of an item with a passkey"))
                .accessibilityIdentifier("passkey-badge")
        }
    }
}

// MARK: skeleton (pass-ios-items-autofill 20)

/// One placeholder row: the real item row's layout and height (monogram, title, subtitle), shimmering unless Reduce Motion is on.
struct SkeletonRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 40
    @State private var dim = false
    var body: some View {
        HStack(spacing: Space.md) {
            RoundedRectangle(cornerRadius: side * 11 / 40, style: .continuous).frame(width: side, height: side)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: "Placeholder title")
                Text(verbatim: "placeholder subtitle").font(.subheadline)
            }
            .redacted(reason: .placeholder)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .foregroundStyle(.quaternary)
        .opacity(dim ? 0.45 : 1)
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.easeInOut(duration: 0.9).repeatForever(autoreverses: true)) { dim = true }
        }
        .accessibilityHidden(true)
    }
}

/// A few skeleton rows for an embedded section.
struct SkeletonRows: View {
    let count: Int
    var body: some View { ForEach(0..<count, id: \.self) { _ in SkeletonRow() } }
}

/// The Home list before the vault index has loaded.
struct SkeletonList: View {
    var body: some View {
        List { Section { SkeletonRows(count: 12) } }
            .listStyle(.insetGrouped)
            .scrollDisabled(true)
            .allowsHitTesting(false)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text("Loading your items"))
            .accessibilityIdentifier("home-skeleton")
    }
}

/// The one delete confirm text (65): the same wherever an item can be deleted. `local`: the offline vault, which only this iPhone has.
enum TrashCopy {
    static func confirm(local: Bool) -> String {
        local ? String(localized: "Moves to Trash. Items stay there until you delete them for good.")
              : String(localized: "Moves to Trash on every device. Items stay there until you delete them for good. Beebeeb Pass on the web removes them after 30 days.")
    }
}

/// The "Undo" toast after a soft delete: lives 8 seconds, then the item stays in the trash. Read by the vault list, so
/// it is still there after the item's own screen closes.
@MainActor final class UndoToast: ObservableObject {
    static let shared = UndoToast()
    struct Pending: Equatable { var vaultId: String, itemId: String, revision: UInt64, title: String }
    @Published private(set) var pending: Pending?
    private var timer: Task<Void, Never>?
    func show(_ p: Pending) {
        timer?.cancel()
        pending = p
        timer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(8))
            if !Task.isCancelled { self?.pending = nil }
        }
    }
    func clear() { timer?.cancel(); pending = nil }
}

struct UndoToastBar: View {
    @Environment(\.theme) private var t
    let title: String
    let undo: () -> Void
    var body: some View {
        HStack(spacing: Space.md) {
            Text("Moved \u{201C}\(title)\u{201D} to Trash").font(.subheadline).foregroundStyle(t.text).lineLimit(1)
            Spacer(minLength: Space.sm)
            Button("Undo", action: undo).font(.subheadline.weight(.semibold)).foregroundStyle(t.accent).accessibilityIdentifier("undo-delete")
        }
        .padding(.horizontal, Space.lg).padding(.vertical, 12)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
        .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
        .padding(.horizontal, Space.lg).padding(.bottom, 84)   // above the floating tab bar
        .accessibilityElement(children: .contain).accessibilityIdentifier("undo-toast")
    }
}
