import SwiftUI

/// One-time codes in emergency access: the owner's yes for a contact, the card that shows and changes it, and what an
/// item of an opened vault says when something is not part of it.

extension EmergencyModel {
    /// Without Pass in the plan nothing here can be changed, except to deny and to revoke.
    nonisolated static var noPlanCopy: String { String(localized: "Pass isn't part of your plan right now, so this can't be changed.") }

    /// The sentence for a refusal in the emergency screens.
    nonisolated static func sentence(_ e: Error) -> String {
        if AppModel.refusedByPlan(raw(e)) { return noPlanCopy }
        // No item and no edit here: a vault that keeps changing, or a check that could not run, is a new try.
        if case PassFfiError.Conflict = e { return AppModel.tryAgainCopy }
        if ["encryption failed", "key_entry_check"].contains(where: { raw(e).contains($0) }) { return AppModel.tryAgainCopy }
        return AppModel.message(e)
    }

    /// Includes the one-time codes for a contact, or leaves them out. Nil when it is done, else what to say.
    func codes(app: AppModel, _ g: EmergencyGrant, allow: Bool) async -> String? {
        let s = app.session, id = g.id
        let err: String? = await Task.detached {
            do { try s.emergencyCodes(id: id, allow: allow); return nil } catch { return Self.sentence(error) }
        }.value
        await refresh(app: app)
        // Also after a failure: some vaults may be written, and a rename with their old revision would be refused.
        if app.session === s { await app.loadVaults() }
        return err
    }
}

/// The card on an own contact: whether they get one-time codes, and the button to change that, with its question.
/// Nothing when it is not known, except for the line about travel mode.
struct EmergencyCodesCard: View {
    @Environment(\.theme) private var t
    let who: String
    let codes: Bool?
    let travel: Bool
    /// The plan lets Pass write; else the card only says how it is.
    let mayWrite: Bool
    let busy: Bool
    /// Another action of the page is running.
    let off: Bool
    let change: (Bool) -> Void
    @State private var asking = false
    /// What the open question is about. Kept apart from `codes`: a refresh under the question must not turn it around.
    @State private var include = true

    var body: some View {
        if let codes {
            VStack(alignment: .leading, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("One-time codes").font(.headline).accessibilityAddTraits(.isHeader)
                    Text(codes ? String(localized: "Including one-time codes.") : String(localized: "\(who) can't use your one-time codes yet."))
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier(codes ? "emergency-codes-on" : "emergency-codes-off")
                }
                if mayWrite {
                    Button { include = !codes; asking = true } label: {
                        HStack(spacing: 8) {
                            if busy { ProgressView() }
                            Text(codes ? "Leave out one-time codes" : "Include one-time codes").font(.headline)
                        }.frame(maxWidth: .infinity)
                    }
                    .buttonStyle(OutlineButtonStyle()).tint(t.text).disabled(off)
                    .accessibilityIdentifier(codes ? "emergency-codes-leave-out" : "emergency-codes-include")
                    .confirmationDialog(include ? Text("Include one-time codes?") : Text("Leave out one-time codes?"),
                                        isPresented: $asking, titleVisibility: .visible) {
                        if include {
                            Button("Include codes") { change(true) }.accessibilityIdentifier("emergency-codes-include-confirm")
                        } else {
                            Button("Leave out codes", role: .destructive) { change(false) }.accessibilityIdentifier("emergency-codes-leave-out-confirm")
                        }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        if include {
                            Text("When your vault is open for \(who), they can also use the one-time codes in it. With a password and a code they can sign in to those accounts.")
                        } else {
                            Text("\(who) no longer gets a code for your accounts. Your passwords stay part of it.")
                        }
                    }
                } else {
                    Text(verbatim: EmergencyModel.noPlanCopy).font(.subheadline).foregroundStyle(t.textSecondary)
                        .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("emergency-codes-no-plan")
                }
            }
            .padding(14).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .accessibilityElement(children: .contain).accessibilityIdentifier("emergency-codes")
        } else if travel {
            InviteBanner(kind: .info, icon: "airplane", title: String(localized: "One-time codes"),
                         text: String(localized: "Travel mode is on. Turn it off to see or change this."), id: "emergency-codes-travel")
        }
    }
}

/// A quiet line in an item of an opened vault, in the place of what is not part of emergency access.
struct EmergencyNote: View {
    @Environment(\.theme) private var t
    let text: String
    let id: String

    static func codeHeld(owner: String) -> String {
        String(localized: "This item also has a one-time code. \(owner) hasn't included codes for you yet.")
    }
    static var beebeebAccount: String {
        String(localized: "This is a Beebeeb account. Its password, codes, notes and other fields are not part of emergency access.")
    }

    var body: some View {
        Text(verbatim: text).font(.subheadline).foregroundStyle(t.textSecondary)
            .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier(id)
    }
}
