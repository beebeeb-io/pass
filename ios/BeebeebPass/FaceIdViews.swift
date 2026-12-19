import SwiftUI

/// PI-01d (Turn on Face ID, account step 2 of the 3) and PI-01e (biometrics unavailable); `local` is the offline
/// create's step 3 of the 5 (PI-K13 / PI-K13b), which turns the Face ID secret on for the local vault. The AutoFill
/// offer is next on both paths (the S frames set the totals).
/// A full-screen step (content, Spacer, buttons at the bottom) that keeps its layout when it fits and scrolls when
/// the text size makes it taller than the screen, so nothing is cut off and the buttons stay reachable.
struct FillOrScroll<C: View>: View {
    @ViewBuilder let content: () -> C
    var body: some View {
        GeometryReader { g in
            ScrollView { content().frame(minHeight: g.size.height) }
                .scrollBounceBehavior(.basedOnSize)
        }
    }
}

struct FaceIdOfferView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var local = false
    /// The fresh account sign-up (pass-ios-launch 117): its step bar, and the answer goes back to the sign-up (true = turn on).
    var step: (Int, Int)? = nil
    var onChoice: ((Bool) -> Void)? = nil
    var choiceError: String? = nil
    var body: some View {
        #if DEBUG
        let ok = app.biometryAvailable && app.debugStageName != "faceid-unavailable"
        #else
        let ok = app.biometryAvailable
        #endif
        FillOrScroll { VStack(spacing: 0) {
            if let step {
                StepProgress(step: step.0, total: step.1, name: String(localized: "Face ID", comment: "Offline setup: name of step 3"))
                    .accessibilityIdentifier("step-bar").frame(minHeight: 44).padding(.top, Space.xl)
            } else if local {
                // The vault exists now, so there is no step back; the bar shows step 3 of the 5.
                StepProgress(step: 3, total: 5, name: String(localized: "Face ID", comment: "Offline setup: name of step 3"))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text("Step 3 of 5: Face ID", comment: "VoiceOver: the progress bar of the offline setup"))
                    .accessibilityIdentifier("step-bar").frame(minHeight: 44).contentShape(Rectangle())
                    .padding(.top, Space.xl)
            } else {
                Wordmark().frame(maxWidth: .infinity, alignment: .leading).padding(.top, Space.xl).accessibilityHidden(true)
            }
            // PI-01d sets the title close under the ring and the text close under the title; the offline step
            // (PI-K13) keeps its wider gaps.
            VStack(spacing: local ? Space.lg : Space.sm) {
                ZStack {
                    Circle().stroke(t.separatorStrong, lineWidth: 3)
                    if ok {
                        Circle().trim(from: 0.0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                            .rotationEffect(.degrees(-90))
                    }
                    Image(systemName: "faceid")
                        .font(.largeTitle.weight(.light)).imageScale(.large).foregroundStyle(ok ? t.text : t.textTertiary)
                }.frame(width: 112, height: 112).padding(.top, 48).accessibilityHidden(true)
                Text(ok ? "Turn on Face ID" : "Face ID isn't available")
                    .font(local ? .title.bold() : .largeTitle.bold())
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                Text(ok
                     ? "Unlock Pass with a glance instead of typing your password. Face ID only unlocks Pass on this iPhone; your face data stays with iOS."
                     : local
                     // PI-K13b: an offline vault has no account, so its password is just "your password".
                     ? "Face ID isn't set up on this iPhone, or Pass isn't allowed to use it. Unlock with your password. You can turn Face ID on later in Settings."
                     : "Face ID isn't set up on this iPhone, or Pass isn't allowed to use it. Unlock with your account password. You can turn Face ID on later in Settings.")
                    .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                ErrorLine(text: onChoice == nil ? app.error : choiceError)
            }.padding(.top, Space.lg)
            Spacer(minLength: Space.lg)
            VStack(spacing: 6) {
                if ok {
                    PrimaryButton(title: String(localized: "Turn on Face ID"), systemImage: "faceid", busy: app.busy, id: "faceid-enable") {
                        if let onChoice { onChoice(true) } else { Task { if local { await app.localEnableFaceID() } else { await app.enableFaceID() } } }
                    }
                    Button("Not now, I'll use my password") { if let onChoice { onChoice(false) } else if local { app.localSkipFaceID() } else { app.endFaceIdOffer() } }
                        .font(.headline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle()).accessibilityIdentifier("faceid-skip")
                } else {
                    PrimaryButton(title: String(localized: "Continue with password"), busy: app.busy, id: "faceid-skip") {
                        if let onChoice { onChoice(false) } else if local { app.localSkipFaceID() } else { app.endFaceIdOffer() }
                    }
                    Button("Open iOS Settings") {
                        if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
                    }.font(.headline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle()).accessibilityIdentifier("faceid-open-settings")
                }
            }
            if !local && step == nil {
                Text("Step 2 of 3", comment: "First run after sign-in: the Face ID step").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 20)
            }
        }.padding(.horizontal, 20).padding(.bottom, 4) }
    }
}
