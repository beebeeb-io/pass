#if DEBUG
import AuthenticationServices
import SwiftUI

/// DEBUG-only (`BB_AUTOFILL_PREVIEW=<frame id>`): the extension's own AutoFillSheet / PasskeySheet in the state of one
/// board frame (PI-09, 09b, 09e, 09f, 09i, O06, O10, O10b), fixture items, no account, no network, as a sheet over a
/// plain page. Sets only `phase`, `all`, `query`, `searching`, `candidates`, `target` on the models.
struct AutoFillPreview: View {
    let frame: String
    @State private var shown = true
    @StateObject private var autofill: AutoFillModel
    @StateObject private var passkey: PasskeyModel

    private static let host = "crm.northwind.studio"

    init(frame: String) {
        self.frame = frame
        let a = AutoFillModel(host: Self.host, pick: { _, _ in }, cancel: {})
        let p = PasskeyModel(op: Self.op(frame), completeRegistration: { _ in }, completeAssertion: { _ in }, done: { _ in })
        Self.configure(frame, a, p)
        _autofill = StateObject(wrappedValue: a)
        _passkey = StateObject(wrappedValue: p)
    }

    private static func usesPasskey(_ f: String) -> Bool { ["PI-09i", "PI-O10", "PI-O10b"].contains(f) }

    private static func op(_ f: String) -> PasskeyOp {
        if f == "PI-09i" {
            return .assert(rp: host, clientDataHash: Data(), allowed: [], credentialID: nil)
        }
        let id = ASPasskeyCredentialIdentity(relyingPartyIdentifier: host, userName: "anna@northwind.studio",
                                             credentialID: Data([1]), userHandle: Data([2]))
        return .register(ASPasskeyCredentialRequest(credentialIdentity: id, clientDataHash: Data(),
                                                    userVerificationPreference: .preferred, supportedAlgorithms: [],
                                                    extensionInput: nil as ASPasskeyRegistrationCredentialExtensionInput?))
    }

    private static let items = [
        AFItem(id: "1", title: "Northwind CRM", user: "anna@northwind.studio", password: "", urls: [host]),
        AFItem(id: "2", title: "Northwind CRM (admin)", user: "crm-admin", password: "", urls: [host]),
        AFItem(id: "3", title: "Payroll", user: "anna.visser", password: "", urls: ["payroll.example"]),
        AFItem(id: "4", title: "Payment gateway", user: "merchant-admin", password: "", urls: ["pay.example"]),
    ]

    private static func configure(_ f: String, _ a: AutoFillModel, _ p: PasskeyModel) {
        switch f {
        case "PI-09", "PI-O06": a.phase = .locked
        case "PI-09b": a.all = items; a.phase = .ready
        case "PI-09e": a.all = items; a.query = "pay"; a.searching = true; a.phase = .ready
        case "PI-09f":
            a.phase = .error("Pass couldn't read the vault on this iPhone, so nothing was filled. Open Pass to check it, then try again.")
        case "PI-09i":
            p.candidates = [PasskeyCandidate(id: "c1", title: "Northwind CRM", user: "anna@northwind.studio", record: "{}")]
            p.phase = .pick
        case "PI-O10": p.phase = .locked
        case "PI-O10b": p.target = "Northwind CRM"; p.phase = .confirmRegister
        default: break
        }
    }

    var body: some View {
        Themed {
            VStack(alignment: .leading, spacing: 12) {
                Text(Self.host).font(.footnote.monospaced())
                Text("Northwind CRM").font(.largeTitle.bold())
                Text("Sign in to continue.").foregroundStyle(.secondary)
                Spacer()
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .accessibilityIdentifier("af-preview-\(frame)")
            .sheet(isPresented: $shown) {
                Themed {
                    if Self.usesPasskey(frame) { PasskeySheet().environmentObject(passkey) }
                    else { AutoFillSheet().environmentObject(autofill) }
                }
                .presentationDetents(frame == "PI-09e" ? [.large] : [.medium, .large])
            }
        }
    }
}
#endif
