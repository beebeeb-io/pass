import BeebeebWide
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
    @State private var manual = false
    @State private var detent: PresentationDetent = .fraction(0.62)

    private var cameraPresent: Bool { AVCaptureDevice.default(for: .video) != nil }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    viewfinder
                    Text("Point the camera at the QR code a site shows when you turn on two-factor. The code is read on this \(BBDevice.word).")
                        .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        .frame(maxWidth: .infinity).padding(.horizontal, 8)
                    if cameraPresent && access != .authorized && !message.isEmpty {
                        Text(message).font(.footnote).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity).accessibilityIdentifier("scan-unavailable")
                        if access == .notDetermined {
                            PrimaryButton(title: String(localized: "Allow camera"), id: "scan-allow") {
                                AVCaptureDevice.requestAccess(for: .video) { _ in
                                    DispatchQueue.main.async { access = AVCaptureDevice.authorizationStatus(for: .video) }
                                }
                            }
                        } else if let u = URL(string: UIApplication.openSettingsURLString) {
                            Button("Open Settings") { UIApplication.shared.open(u) }.accessibilityIdentifier("scan-settings")
                        }
                    }
                    if manual {
                        AdaptiveStack {
                            TextField("Setup key or otpauth:// link", text: $pasted)
                                .textInputAutocapitalization(.never).autocorrectionDisabled().font(.bbMono)
                                .accessibilityIdentifier("scan-paste")
                            Button("Paste") { pasted = UIPasteboard.general.string ?? pasted }.accessibilityIdentifier("scan-paste-clipboard")
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12)
                        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                        PrimaryButton(title: String(localized: "Use this key"), id: "scan-use") {
                            let s = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !s.isEmpty { onCode(s); dismiss() }
                        }
                    } else {
                        Button { manual = true } label: {
                            Text("Enter a setup key instead").font(.body.weight(.semibold)).foregroundStyle(t.text)
                                .frame(maxWidth: .infinity, minHeight: 44)
                                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                                .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
                        }
                        .buttonStyle(.plain).accessibilityIdentifier("scan-manual")
                    }
                }
                .padding(16)
            }
            .background(t.bg)
            .navigationTitle("Scan setup key").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).foregroundStyle(t.text).accessibilityIdentifier("scan-cancel") } }
        }
        // PI-07n: a partial sheet over the editor; typing a key by hand takes the full height.
        .presentationDetents([.fraction(0.62), .large], selection: $detent)
        .onChange(of: manual) { if manual { detent = .large } }
    }

    private var viewfinder: some View {
        ZStack {
            RoundedRectangle(cornerRadius: Radius.xl + 6).fill(t.field)
            if cameraPresent && access == .authorized {
                QRCamera { code in onCode(code); dismiss() }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.xl + 6))
                    .accessibilityElement().accessibilityLabel("Camera view").accessibilityIdentifier("scan-camera")
            }
            RoundedRectangle(cornerRadius: 22).fill(t.field).overlay(RoundedRectangle(cornerRadius: 22).stroke(t.text, lineWidth: 2))
                .frame(width: 150, height: 150).opacity(access == .authorized && cameraPresent ? 0 : 1)
            Image(systemName: "plus.viewfinder").font(.largeTitle).imageScale(.large).foregroundStyle(t.textSecondary)
                .opacity(access == .authorized && cameraPresent ? 0 : 1).accessibilityHidden(true)   // decoration: the text below explains
        }
        .frame(height: 250)
    }

    private var message: String {
        if !cameraPresent { return String(localized: "This device has no camera, so it can't scan. Paste the setup key instead.") }
        switch access {
        case .notDetermined: return String(localized: "Pass needs the camera to read the QR code. The picture never leaves this \(BBDevice.word).")
        case .denied, .restricted: return String(localized: "Camera access is off for Pass. Turn it on in Settings, or paste the setup key.")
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
