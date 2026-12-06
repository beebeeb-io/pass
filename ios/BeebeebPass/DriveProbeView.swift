#if DEBUG
import SwiftUI

/// DEBUG-only probe screen (`BB_DRIVE_PROBE=1`). Yes/no facts, then one prompt and its result.
/// Key bytes are overwritten at once and never shown or logged.
struct DriveProbeView: View {
    @State private var text = "probing"

    var body: some View {
        Text(text)
            .font(.system(.footnote, design: .monospaced))
            .accessibilityIdentifier("drive-probe")
            .padding()
            .task {
                guard let base = URL(string: AppModel.apiBase) else { text = "no pass api base"; return }
                let facts = DriveKeychain.probeFacts(passApiBase: base)
                    .map { "\($0.0): \($0.1 ? "yes" : "no")" }
                text = facts.joined(separator: "\n") + "\nunwrap: asking"
                let result = await DriveKeychain.unwrapMasterKey(reason: "Probe: read Beebeeb Drive's key")
                let line: String
                switch result {
                case .key(var bytes):
                    line = "unwrap \(bytes.count)"
                    for i in bytes.indices { bytes[i] = 0 }
                case .cancelled: line = "unwrap: cancelled"
                case .failed: line = "unwrap: failed"
                case .unavailable: line = "unwrap: unavailable"
                }
                text = facts.joined(separator: "\n") + "\n" + line
            }
    }
}
#endif
