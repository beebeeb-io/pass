import AuthenticationServices
import Foundation
import LocalAuthentication
import SwiftUI
import UIKit

/// Credential Exchange (iOS 26): move passwords and passkeys between Pass and another app through the system, no file.
/// Import: iOS launches Pass with the exchange activity; the CXF document goes to the Import screen as source
/// "Another app (direct)", titled with the sending app's name (format `cxf`), which previews, imports and reports it like any other source.
/// Export: ExportView > "Export to another app" hands the vault's CXF to `ASCredentialExportManager` after Face ID.
@MainActor
final class CredentialExchangeInbox: ObservableObject {
    static let shared = CredentialExchangeInbox()
    /// A CXF document waiting for the Import screen. The screen takes it (and clears it) when it opens.
    @Published private(set) var pending: Data?
    /// Display name of the app that sent it (ASExportedCredentialData.exporterDisplayName), for the preview title.
    private(set) var exporterName: String?
    @Published var failure: String?

    func put(_ data: Data, exporter: String? = nil) { exporterName = exporter; pending = data; failure = nil }
    func take() -> Data? { defer { pending = nil }; return pending }
}

enum CredentialExchange {
    /// The ONE switch for direct Apple Passwords import: the Import row, the system activity handler and the Info.plist
    /// keys (main app NSUserActivityTypes; AutoFill extension SupportsCredentialExchange) ship together, so Pass shows as an
    /// import destination in other apps' "Export passwords" sheet (iOS 26). The activity is held until the vault is
    /// unlocked (MainTabs shows the Import screen then). Off, the app would never receive an export.
    static let importEnabled = true

    /// Hands the system's exchange activity to `handle` only when the import flag is on.
    struct ImportHandler: ViewModifier {
        let model: AppModel
        func body(content: Content) -> some View {
            if CredentialExchange.importEnabled {
                content.onContinueUserActivity(CredentialExchange.activityType) { activity in
                    Task { await CredentialExchange.handle(activity, model: model) }
                }
            } else { content }
        }
    }

    /// The activity type iOS continues into the app with.
    static var activityType: String { ASCredentialExchangeActivity }

    enum Failure: Error { case noToken, unreadable, cancelled, writing }

    /// The scene hands the activity over: fetch the CXF data from the system and queue it for the Import screen.
    @MainActor static func handle(_ activity: NSUserActivity, model: AppModel) async {
        let inbox = CredentialExchangeInbox.shared
        guard importEnabled else { return }
        guard let token = activity.userInfo?[ASCredentialImportToken] as? UUID else {
            inbox.failure = String(localized: "Apple Passwords didn't send anything. Start the move again from Passwords."); return
        }
        do {
            let received = try await ASCredentialImportManager().importCredentials(token: token)
            inbox.put(try encode(received), exporter: received.exporterDisplayName)
        } catch {
            inbox.failure = String(localized: "That move couldn't be read. Start it again from Passwords, or import a file instead.")
        }
    }

    // MARK: CXF JSON <-> the system's typed document

    /// CXF dates are seconds since 1970 and binary fields base64url without padding; the crate reads that.
    static func encode(_ d: ASExportedCredentialData) throws -> Data {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .secondsSince1970
        e.dataEncodingStrategy = .custom { data, enc in
            var c = enc.singleValueContainer()
            try c.encode(data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
                .replacingOccurrences(of: "=", with: ""))
        }
        return try e.encode(d)
    }

    static func decode(_ data: Data) throws -> ASExportedCredentialData {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .secondsSince1970
        d.dataDecodingStrategy = .custom { dec in
            let s = try dec.singleValueContainer().decode(String.self).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
            guard let out = Data(base64Encoded: s + String(repeating: "=", count: (4 - s.count % 4) % 4)) else {
                throw DecodingError.dataCorrupted(.init(codingPath: dec.codingPath, debugDescription: "base64url"))
            }
            return out
        }
        return try d.decode(ASExportedCredentialData.self, from: data)
    }

    // MARK: export

    /// Face ID (or the passcode) first: the export carries passkey private keys.
    static func confirm() async -> Bool {
        let c = LAContext()
        return (try? await c.evaluatePolicy(.deviceOwnerAuthentication,
                                            localizedReason: String(localized: "Confirm it's you to move your passwords to another app."))) ?? false
    }

    private static var anchor: ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first(where: \.isKeyWindow) ?? scenes.first.map { UIWindow(windowScene: $0) } ?? UIWindow()
    }

    /// Exports the vaults to the app the user picks in the system sheet. The CXF buffer is zeroed after use.
    static func export(session: PassSession, vaultIds: [String]) async throws {
        guard await confirm() else { throw Failure.cancelled }
        let s = session
        var bytes = [UInt8](try await Task.detached(priority: .userInitiated) { try s.exportCxf(vaultIds: vaultIds) }.value)
        defer { ExportFiles.wipe(&bytes) }
        let doc: ASExportedCredentialData
        do { doc = try decode(Data(bytes)) } catch { throw Failure.unreadable }
        let manager = ASCredentialExportManager(presentationAnchor: anchor)
        _ = try await manager.requestExport()
        try await manager.exportCredentials(doc)
    }
}
