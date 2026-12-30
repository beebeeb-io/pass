import SwiftUI
import BeebeebWide

/// PI-21f..21j: the safety-number compare step of the share sheet.

/// What core returned for a share that needs a compare: `compare_required:{digits,key_fp}` or
/// `peer_key_changed:{user_id,old_digits,new_digits,new_key_fp}`.
struct CompareInfo: Equatable {
    var digits: String      // core's safety number: groups of digits separated by spaces
    var keyFp: String       // hex fingerprint of the key those digits cover; goes back into share_item
    var userId: String?     // only for a changed key: needed to re-pin after the compare
    var changed: Bool
    var comparedOn: Date?   // when the old key was compared, if this device knows it

    var groups: [String] { digits.split(separator: " ").map(String.init) }
}

enum ShareOutcome {
    case done
    case compare(CompareInfo)
    case unknownRecipient
    case failed(String)
}

/// A pin of a person this device compared before (core's `peers_list`).
struct PeerPin: Decodable {
    let email: String
    let compared: Bool
    let pinnedAt: Int64
    let userId: String
    enum CodingKeys: String, CodingKey { case email, compared, pinnedAt = "pinned_at", userId = "user_id" }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        email = try c.decodeIfPresent(String.self, forKey: .email) ?? ""
        compared = try c.decodeIfPresent(Bool.self, forKey: .compared) ?? false
        pinnedAt = try c.decodeIfPresent(Int64.self, forKey: .pinnedAt) ?? 0
        userId = try c.decodeIfPresent(String.self, forKey: .userId) ?? ""
    }
    var date: Date? { pinnedAt > 0 ? Date(timeIntervalSince1970: Double(pinnedAt) / 1000) : nil }
}

enum CompareCodec {
    /// The JSON after `code:` in an error message, or nil when the message is not that code.
    static func body(_ message: String, code: String) -> [String: Any]? {
        guard let r = message.range(of: code + ":") else { return nil }
        let rest = String(message[r.upperBound...])
        guard let data = rest.data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) as? [String: Any]
        else {
            // Trailing text after the JSON: cut at the last closing brace.
            guard let end = rest.lastIndex(of: "}"), let d = String(rest[...end]).data(using: .utf8) else { return nil }
            return (try? JSONSerialization.jsonObject(with: d)) as? [String: Any]
        }
        return o
    }

    static func outcome(for message: String, pin: PeerPin?) -> ShareOutcome? {
        if let b = body(message, code: "compare_required"), let d = b["digits"] as? String, let fp = b["key_fp"] as? String {
            return .compare(CompareInfo(digits: d, keyFp: fp, userId: nil, changed: false, comparedOn: nil))
        }
        if let b = body(message, code: "peer_key_changed"), let d = b["new_digits"] as? String, let fp = b["new_key_fp"] as? String {
            return .compare(CompareInfo(digits: d, keyFp: fp, userId: b["user_id"] as? String, changed: true,
                                        comparedOn: pin?.compared == true ? pin?.date : nil))
        }
        if message.contains("unknown_recipient") { return .unknownRecipient }
        return nil
    }

    static func pins(_ json: String?) -> [PeerPin] {
        guard let json, let d = json.data(using: .utf8) else { return [] }
        return (try? JSONDecoder().decode([PeerPin].self, from: d)) ?? []
    }

    /// "3 Mar 2026": the frames' day-month-year order, with the month in the user's language.
    static func day(_ d: Date) -> String {
        let f = DateFormatter(); f.locale = .current; f.dateFormat = "d MMM yyyy"
        return f.string(from: d)
    }
}

/// Small status pill: Found, Verified, Groups match, Didn't match, Key changed.
struct StatusPill: View {
    enum Kind { case green, red }
    @Environment(\.theme) private var t
    let text: String
    let icon: String
    var kind: Kind = .green
    var id: String
    var body: some View {
        let c = kind == .green ? t.greenText : t.redText
        HStack(spacing: 4) {
            Image(systemName: icon).font(.caption2.weight(.bold)).accessibilityHidden(true)
            Text(text).font(.caption.weight(.semibold))
        }
        .padding(.horizontal, 8).padding(.vertical, 4)
        .foregroundStyle(c).background(c.opacity(0.16), in: Capsule())
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// The fingerprint groups in a mono grid, readable one by one.
struct FingerprintGroups: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.bbWidth) private var width
    @Environment(\.bbWindow) private var window
    @ScaledMetric(relativeTo: .title2) private var grow: CGFloat = 1
    let groups: [String]
    var body: some View {
        // Four across as the frames draw them; two across at the accessibility sizes, so a group is never shrunk or cut.
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), alignment: .leading), count: typeSize.isAccessibilitySize ? 2 : 4), alignment: .leading, spacing: 10) {
            ForEach(Array(groups.enumerated()), id: \.offset) { i, g in
                Text(verbatim: g).font(width == .narrow ? .system(.callout, design: .monospaced) : .system(size: (window.fold == nil ? 22 : 20) * grow, design: .monospaced)).foregroundStyle(t.text).lineLimit(1).minimumScaleFactor(0.6)
                    .accessibilityLabel(Text("Group \(i + 1): \(g.map(String.init).joined(separator: " "))",
                                             comment: "VoiceOver: one group of a safety number; the second value is its digits, read one by one"))
            }
        }.accessibilityElement(children: .contain).accessibilityIdentifier("compare-groups")
    }
}

enum ComparePhase { case ask, matched, mismatch }

/// PI-21f / 21g / 21h / 21j card under the address field.
struct CompareCard: View {
    @Environment(\.theme) private var t
    let info: CompareInfo
    let email: String
    let phase: ComparePhase
    let onMatch: () -> Void
    let onMismatch: () -> Void
    let onUndo: () -> Void
    let onAgain: () -> Void
    /// Set for a whole-vault approve (PI-21q..s): the wording is about approving that vault, not sharing.
    var vaultName: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if info.changed && phase != .mismatch {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "shield").foregroundStyle(t.redText).padding(.top, 2).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Key changed for \(email)").font(.subheadline.weight(.semibold))
                        Text(info.comparedOn.map { String(localized: "It is not the key you compared on \(CompareCodec.day($0)).", comment: "The value is a date such as 3 Mar 2026") }
                             ?? String(localized: "It is not the key you saw before."))
                            .font(.subheadline).foregroundStyle(t.textSecondary)
                        Text("Compare the new groups before you share.").font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
                    .background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
                    .accessibilityElement(children: .combine).accessibilityIdentifier("compare-key-changed")
            }
            if phase == .mismatch {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "shield").foregroundStyle(t.redText).padding(.top, 2).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(vaultName != nil ? "Don't approve this key" : "Don't share with this key").font(.subheadline.weight(.semibold))
                        Text(vaultName != nil ? "The groups don't match, so this key may not be theirs. Nothing was shared. Check the address with them." : "The groups don't match, so this key may not be theirs. Nothing was shared. Check that the address is right.")
                            .font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
                    .background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
                    .accessibilityElement(children: .combine).accessibilityIdentifier("compare-mismatch-banner")
            }
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text(info.changed ? "New safety number" : "Safety number")
                        .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 6)
                    if phase == .matched { StatusPill(text: String(localized: "Groups match"), icon: "checkmark", id: "compare-pill-match") }
                    if phase == .mismatch { StatusPill(text: String(localized: "Didn't match", comment: "Safety number: the groups were compared and differ"), icon: "xmark", kind: .red, id: "compare-pill-mismatch") }
                }
                FingerprintGroups(groups: info.groups)
                switch phase {
                case .ask:
                    Text(vaultName.map { String(localized: "Ask them to read theirs out loud. If every group matches, only they can open \($0).", comment: "The value is a vault's name") } ?? String(localized: "Ask them to read theirs out loud. If every group matches, only they can open what you share."))
                        .font(.subheadline).foregroundStyle(t.textSecondary)
                    VStack(spacing: 6) {
                        GlassButton(title: String(localized: "The groups match"), systemImage: "checkmark", id: "compare-match", action: onMatch)
                        Button(action: onMismatch) {
                            Label("They don't match", systemImage: "xmark").font(.headline).frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
                        }.buttonStyle(.plain).hoverEffect(.highlight).foregroundStyle(t.text).accessibilityIdentifier("compare-nomatch")
                    }
                case .matched:
                    Text(vaultName.map { String(localized: "You compared these. Approve to share \($0) with them.", comment: "The value is a vault's name") } ?? String(localized: "You compared these. Pass asks again only if their key changes."))
                        .font(.subheadline).foregroundStyle(t.textSecondary)
                    GlassButton(title: String(localized: "Undo", comment: "Safety number: take back 'The groups match'"), systemImage: "arrow.uturn.backward", id: "compare-undo", action: onUndo)
                case .mismatch:
                    Text("Compare again only when you can hear them yourself: in person, or on a call you started.")
                        .font(.subheadline).foregroundStyle(t.textSecondary)
                    GlassButton(title: String(localized: "Compare again"), systemImage: "arrow.clockwise", id: "compare-again", action: onAgain)
                }
            }
            .padding(14).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

/// PI-21i: a person compared before.
struct VerifiedCard: View {
    @Environment(\.theme) private var t
    let email: String
    let date: Date?
    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: "shield").font(.title3).foregroundStyle(t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(date.map { String(localized: "Key compared on \(CompareCodec.day($0))", comment: "The value is a date such as 3 Mar 2026") } ?? String(localized: "Key compared")).font(.title3)
                Text("Pass asks again only if the key changes.").font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 14).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .accessibilityElement(children: .combine).accessibilityIdentifier("share-verified-card")
    }
}

/// PI-21b: no Beebeeb account for the address.
struct UnknownRecipientNote: View {
    @Environment(\.theme) private var t
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("No Beebeeb account for this address. They need one to receive shared items.")
                .font(.footnote).foregroundStyle(t.redText).padding(.leading, 4).accessibilityIdentifier("share-unknown")
            ShareLink(item: String(localized: "Join me on Beebeeb so I can share with you: https://beebeeb.io", comment: "The message sent to someone without a Beebeeb account")) {
                Label("Send an invite to Beebeeb", systemImage: "envelope").font(.headline).frame(maxWidth: .infinity, minHeight: 34)
            }.buttonStyle(.glass).controlSize(.large).hoverEffect(.highlight).accessibilityIdentifier("share-send-invite")
        }
    }
}
