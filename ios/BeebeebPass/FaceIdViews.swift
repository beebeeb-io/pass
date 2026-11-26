import SwiftUI

/// PI-01d (Turn on Face ID, step 2 of 2) and PI-01e (biometrics unavailable); `local` is the offline create's
/// step 3 of 4 (PI-K13 / PI-K13b), which turns the Face ID secret on for the local vault.
struct FaceIdOfferView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var local = false
    var body: some View {
        #if DEBUG
        let ok = app.biometryAvailable && app.debugStageName != "faceid-unavailable"
        #else
        let ok = app.biometryAvailable
        #endif
        VStack(spacing: 0) {
            if local {
                // The vault exists now, so there is no step back; the bar shows 3 of 4.
                VStack(alignment: .leading, spacing: 12) {
                    Color.clear.frame(height: 22)
                    HStack(spacing: 8) {
                        HStack(spacing: 8) {
                            ForEach(1...4, id: \.self) { i in
                                Capsule().fill(i <= 3 ? t.text : t.cardBorder).frame(height: 2)
                                    .accessibilityIdentifier(i <= 3 ? "step-seg-on" : "step-seg-off")
                            }
                        }
                        Text("3 of 4").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize()
                        Text("Face ID").font(.system(size: 13, design: .monospaced)).foregroundStyle(t.textSecondary).fixedSize()
                    }.accessibilityIdentifier("step-bar")
                }.padding(.top, Space.xl)
            } else {
                Wordmark().frame(maxWidth: .infinity, alignment: .leading).padding(.top, Space.xl)
            }
            VStack(spacing: Space.lg) {
                ZStack {
                    Circle().stroke(t.separatorStrong, lineWidth: 3)
                    if ok {
                        Circle().trim(from: 0.0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                            .rotationEffect(.degrees(-30))
                    }
                    Image(systemName: "faceid")
                        .font(.system(size: 52, weight: .light)).foregroundStyle(ok ? t.text : t.textTertiary)
                }.frame(width: 112, height: 112).padding(.top, 48)
                Text(ok ? "Turn on Face ID" : "Face ID isn't available")
                    .font(.system(size: 30, weight: .bold))
                Text(ok
                     ? "Unlock Pass with a glance instead of typing your password. Face ID only unlocks Pass on this iPhone; your face data stays with iOS."
                     : "Face ID isn't set up on this iPhone, or Pass isn't allowed to use it. Unlock with your account password. You can turn Face ID on later in Settings.")
                    .font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                ErrorLine(text: app.error)
            }.padding(.top, Space.lg)
            Spacer()
            VStack(spacing: 6) {
                if ok {
                    PrimaryButton(title: "Turn on Face ID", busy: app.busy, id: "faceid-enable") {
                        Task { if local { await app.localEnableFaceID() } else { await app.enableFaceID() } }
                    }
                    Button("Not now, I'll use my password") { if local { app.localSkipFaceID() } else { Task { await app.finishOffer() } } }
                        .font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-skip")
                } else {
                    PrimaryButton(title: "Continue with password", busy: app.busy, id: "faceid-skip") {
                        if local { app.localSkipFaceID() } else { Task { await app.finishOffer() } }
                    }
                    Button("Open iOS Settings") {
                        if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
                    }.font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-open-settings")
                }
            }
            if !local {
                Text("Step 2 of 2").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary)
                    .padding(.top, 20)
            }
        }.padding(.horizontal, 20).padding(.bottom, 4)
    }
}
