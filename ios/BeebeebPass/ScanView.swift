import SwiftUI
import AVFoundation

/// PI-07 (Scan): read an otpauth:// QR code with the camera. Where no camera is usable (simulator, access
/// denied) the sheet explains why and offers pasting the setup key instead. The code is validated by the
/// editor through the crate (totpState); this only reads the QR payload.
struct ScanView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    let onCode: (String) -> Void
    @State private var access: AVAuthorizationStatus = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var pasted = ""

    private var cameraPresent: Bool { AVCaptureDevice.default(for: .video) != nil }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: Space.lg) {
                if cameraPresent && access == .authorized {
                    QRCamera { code in onCode(code); dismiss() }
                        .frame(height: 320).clipShape(RoundedRectangle(cornerRadius: Radius.xl))
                        .accessibilityIdentifier("scan-camera")
                    Text("Point the camera at the QR code from the site you are adding.")
                        .font(.system(size: 14)).foregroundStyle(t.textSecondary)
                } else {
                    VStack(spacing: 10) {
                        Image(systemName: "camera.viewfinder").font(.system(size: 40)).foregroundStyle(t.textTertiary)
                        Text(message).font(.system(size: 15)).multilineTextAlignment(.center).foregroundStyle(t.textSecondary)
                            .accessibilityIdentifier("scan-unavailable")
                        if cameraPresent && access == .notDetermined {
                            PrimaryButton(title: "Allow camera", id: "scan-allow") {
                                AVCaptureDevice.requestAccess(for: .video) { _ in
                                    DispatchQueue.main.async { access = AVCaptureDevice.authorizationStatus(for: .video) }
                                }
                            }
                        } else if cameraPresent, let u = URL(string: UIApplication.openSettingsURLString) {
                            Button("Open Settings") { UIApplication.shared.open(u) }.accessibilityIdentifier("scan-settings")
                        }
                    }
                    .frame(maxWidth: .infinity).padding(20)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                }
                Text("Or paste the setup key").font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary)
                HStack {
                    TextField("Setup key or otpauth:// link", text: $pasted)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(.bbMono)
                        .accessibilityIdentifier("scan-paste")
                    Button("Paste") { pasted = UIPasteboard.general.string ?? pasted }.accessibilityIdentifier("scan-paste-clipboard")
                }
                .padding(.horizontal, 14).padding(.vertical, 12)
                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                PrimaryButton(title: "Use this key", id: "scan-use") {
                    let s = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !s.isEmpty { onCode(s); dismiss() }
                }
                Spacer()
            }
            .padding(16).background(t.surface)
            .navigationTitle("Scan QR code").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("scan-cancel") } }
        }
        .presentationBackground(t.surface)
    }

    private var message: String {
        if !cameraPresent { return "This device has no camera, so it can't scan. Paste the setup key instead." }
        switch access {
        case .notDetermined: return "Pass needs the camera to read the QR code. The picture never leaves this iPhone."
        case .denied, .restricted: return "Camera access is off for Pass. Turn it on in Settings, or paste the setup key."
        default: return ""
        }
    }
}

private struct QRCamera: UIViewControllerRepresentable {
    let onCode: (String) -> Void
    func makeUIViewController(context: Context) -> QRController { QRController(onCode: onCode) }
    func updateUIViewController(_ vc: QRController, context: Context) {}
}

private final class QRController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    private let session = AVCaptureSession()
    private let onCode: (String) -> Void
    private var layer: AVCaptureVideoPreviewLayer?
    private var done = false
    init(onCode: @escaping (String) -> Void) { self.onCode = onCode; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        guard let cam = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: cam),
              session.canAddInput(input) else { return }
        session.addInput(input)
        let out = AVCaptureMetadataOutput()
        guard session.canAddOutput(out) else { return }
        session.addOutput(out)
        out.setMetadataObjectsDelegate(self, queue: .main)
        out.metadataObjectTypes = [.qr]
        let l = AVCaptureVideoPreviewLayer(session: session)
        l.videoGravity = .resizeAspectFill
        view.layer.addSublayer(l); layer = l
        DispatchQueue.global(qos: .userInitiated).async { [session] in session.startRunning() }
    }
    override func viewDidLayoutSubviews() { super.viewDidLayoutSubviews(); layer?.frame = view.bounds }
    override func viewDidDisappear(_ animated: Bool) { super.viewDidDisappear(animated); session.stopRunning() }

    func metadataOutput(_ o: AVCaptureMetadataOutput, didOutput objs: [AVMetadataObject], from: AVCaptureConnection) {
        guard !done, let s = (objs.first as? AVMetadataMachineReadableCodeObject)?.stringValue,
              s.lowercased().hasPrefix("otpauth://") else { return }
        done = true
        onCode(s)
    }
}
