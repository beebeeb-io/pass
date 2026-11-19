import SwiftUI

/// PI-01d (Turn on Face ID, step 2 of 2) and PI-01e (biometrics unavailable).
struct FaceIdOfferView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var body: some View {
        VStack(spacing: Space.lg) {
            Wordmark().frame(maxWidth: .infinity, alignment: .leading).padding(.top, Space.xl)
            Spacer()
            Image(systemName: "faceid")
                .font(.system(size: 64, weight: .light)).foregroundStyle(app.biometryAvailable ? t.text : t.textTertiary)
            Text(app.biometryAvailable ? "Turn on Face ID" : "Face ID isn't available")
                .font(.system(size: 30, weight: .bold))
            Text(app.biometryAvailable
                 ? "Unlock Pass with a glance instead of typing your password. Face ID only unlocks Pass on this iPhone; your face data stays with iOS."
                 : "Set up Face ID in iOS Settings to unlock Pass with a glance. Until then you unlock with your password.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            ErrorLine(text: app.error)
            Spacer()
            if app.biometryAvailable {
                PrimaryButton(title: "Turn on Face ID", busy: app.busy, id: "faceid-enable") { Task { await app.enableFaceID() } }
            }
            Button(app.biometryAvailable ? "Not now, I'll use my password" : "Continue with my password") {
                Task { await app.finishOffer() }
            }.font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-skip")
            Text("Step 2 of 2").font(.bbMono).font(.system(size: 12)).foregroundStyle(t.textTertiary)
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }
}
