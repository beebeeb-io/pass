import os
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

/// The one main button (Guus 12-22): flat, corners of 10, no glass and no glow. Amber with dark ink (white words when off in
/// dark mode); `danger` is the same button in red with white words, for what deletes or removes.
struct MainButtonStyle: ButtonStyle {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    var danger = false
    /// As wide as the page and 50 pt high; false: as wide as its words, 44 pt.
    var wide = true
    /// At work: full colour, although it cannot be pressed.
    var busy = false
    private var live: Bool { enabled || busy }
    private var fill: Color { danger ? (live ? t.redFill : t.redTint) : live ? t.accent : t.accentDim }
    private var ink: Color {
        if danger { return live ? .white : t.redText }
        return t.dark && !live ? .white : t.accentTextOn.opacity(live ? 1 : 0.75)
    }
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(wide ? .headline : .body.weight(.semibold)).foregroundStyle(ink)
            .multilineTextAlignment(.center)
            .padding(.horizontal, wide ? Space.lg : 14).padding(.vertical, Space.sm)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: wide ? 50 : 44)
            .background(fill, in: RoundedRectangle(cornerRadius: Radius.main))
            .opacity(configuration.isPressed ? 0.8 : 1)
            .contentShape(RoundedRectangle(cornerRadius: Radius.main))
    }
}

extension ButtonStyle where Self == MainButtonStyle {
    static var main: MainButtonStyle { MainButtonStyle() }
    static var mainDanger: MainButtonStyle { MainButtonStyle(danger: true) }
    static func main(danger: Bool = false, wide: Bool) -> MainButtonStyle { MainButtonStyle(danger: danger, wide: wide) }
}

struct PrimaryButton: View {
    @Environment(\.theme) private var t
    let title: String
    var systemImage: String? = nil
    /// Degrees applied to the `systemImage` glyph only (the frames' tilted key).
    var imageRotation: Double = 0
    var busy = false
    var danger = false
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    HStack(spacing: 8) {
                        ProgressView().tint(danger ? .white : t.accentTextOn)
                        Text(title)
                    }
                } else if let systemImage {
                    HStack(spacing: 8) {
                        Image(systemName: systemImage).rotationEffect(.degrees(imageRotation)).accessibilityHidden(true)
                        Text(title)
                    }
                } else {
                    Text(title)
                }
            }
        }
        .buttonStyle(MainButtonStyle(danger: danger, busy: busy))
        .disabled(busy).accessibilityLabel(title).accessibilityIdentifier(id)
    }
}

/// The flat outlined button beside or under a main button: the same corners and height.
struct QuietButton: View {
    @Environment(\.theme) private var t
    let title: String
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text(title).font(.body.weight(.semibold)).foregroundStyle(t.text).multilineTextAlignment(.center)
                .padding(.horizontal, 14).padding(.vertical, Space.sm).frame(maxWidth: .infinity, minHeight: 50)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.main))
                .overlay(RoundedRectangle(cornerRadius: Radius.main).strokeBorder(t.separatorStrong, lineWidth: 1))
                .contentShape(RoundedRectangle(cornerRadius: Radius.main))
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }
}

/// Red words of a button without a fill, dimmed while it is off. The tint is for the icon in a list row.
private struct RedWords: ViewModifier {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    let busy: Bool
    func body(content: Content) -> some View {
        content.foregroundStyle(t.redText).tint(t.redText).opacity(enabled || busy ? 1 : 0.45)
    }
}
/// Goes on the button's label.
extension View { func redWords(busy: Bool = false) -> some View { modifier(RedWords(busy: busy)) } }

/// The I and O of Settings > Accessibility > Display & Text Size > On/Off Labels.
private struct SwitchMark: View {
    @Environment(\.theme) private var t
    let on: Bool
    @State private var shown = UIAccessibility.isOnOffSwitchLabelsEnabled
    var body: some View {
        ZStack {
            if shown {
                if on { Capsule().fill(t.accentTextOn).frame(width: 2, height: 11) }
                else { Circle().strokeBorder(t.textSecondary, lineWidth: 1.5).frame(width: 10, height: 10) }
            }
        }
        .frame(width: 10).padding(.horizontal, 8)
        .onReceive(NotificationCenter.default.publisher(for: UIAccessibility.onOffSwitchLabelsDidChangeNotification)) { _ in
            shown = UIAccessibility.isOnOffSwitchLabelsEnabled
        }
    }
}

/// A switch that is on: a dark dot on amber (Guus 12-22) with a dark amber line. Off, and everything VoiceOver says, is the
/// system's switch; it takes a tap and a slide.
struct BBSwitchStyle: ToggleStyle {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var direction
    /// One change per gesture: a slide towards the end is on, towards the start off; the tap only counts when it was no slide.
    private func change(_ configuration: Configuration) -> some Gesture {
        DragGesture(minimumDistance: 12, coordinateSpace: .global).exclusively(before: TapGesture()).onEnded { value in
            switch value {
            case .first(let drag):
                let x = drag.translation.width * (direction == .rightToLeft ? -1 : 1)
                guard abs(x) >= 8, abs(x) > abs(drag.translation.height) else { return }
                if configuration.isOn != (x > 0) { configuration.isOn = x > 0 }
            case .second:
                configuration.isOn.toggle()
            }
        }
    }
    func makeBody(configuration: Configuration) -> some View {
        let on = configuration.isOn
        HStack(spacing: Space.md) {
            configuration.label.frame(maxWidth: .infinity, alignment: .leading)
            Capsule().fill(on ? t.accent : Color(.systemFill))
                .overlay(Capsule().strokeBorder(on ? t.accentDeep : .clear, lineWidth: 1))
                .overlay(alignment: on ? .leading : .trailing) { SwitchMark(on: on) }
                .overlay(alignment: on ? .trailing : .leading) {
                    Circle().fill(on ? t.accentTextOn : .white).padding(3).shadow(color: .black.opacity(on ? 0 : 0.15), radius: 1, y: 1)
                }
                .frame(width: 51, height: 31)
                .opacity(enabled ? 1 : 0.5)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: on)
                .contentShape(Rectangle())
                .gesture(change(configuration))
        }
        .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.switch) }
        // The element is the whole row; a press by its id lands on the switch at its end.
        .accessibilityActivationPoint(UnitPoint(x: direction == .rightToLeft ? 0.04 : 0.96, y: 0.5))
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
    /// A sheet on the opaque theme surface instead of Liquid Glass, with Pass's own switch.
    func bbSheet(_ t: Theme) -> some View { self.toggleStyle(BBSwitchStyle()).presentationBackground(t.bg) }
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
        local ? String(localized: "Moves to Trash. You can restore it there for 30 days.")
              : String(localized: "Moves to Trash on every device. You can restore it there for 30 days.")
    }
}

/// An item someone is busy with: it is open in the editor, or in the Undo toast. As long as this lives, the emptying of old Trash
/// (`TrashSweep`) leaves the item alone. That runs off the main actor, so the ids are behind a lock.
final class ItemInUse {
    private static let held = OSAllocatedUnfairLock(initialState: [String: Int]())
    static var ids: Set<String> { held.withLock { Set($0.keys) } }
    private let id: String
    init(_ id: String) { self.id = id; Self.held.withLock { $0[id, default: 0] += 1 } }
    deinit {
        Self.held.withLock { [id] held in
            let left = (held[id] ?? 1) - 1
            held[id] = left > 0 ? left : nil
        }
    }
}

/// The "Undo" toast after a soft delete: lives 8 seconds, then the item stays in the trash. Read by the vault list, so
/// it is still there after the item's own screen closes.
@MainActor final class UndoToast: ObservableObject {
    static let shared = UndoToast()
    struct Pending: Equatable { var vaultId: String, itemId: String, revision: UInt64, title: String }
    @Published private(set) var pending: Pending? { didSet { inUse = pending.map { ItemInUse($0.itemId) } } }
    private var inUse: ItemInUse?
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
            Button("Undo", action: undo).font(.subheadline.weight(.semibold)).foregroundStyle(t.accentDeep).accessibilityIdentifier("undo-delete")
        }
        .padding(.horizontal, Space.lg).padding(.vertical, 12)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
        .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
        .padding(.horizontal, Space.lg).padding(.bottom, 84)   // above the floating tab bar
        .accessibilityElement(children: .contain).accessibilityIdentifier("undo-toast")
    }
}
