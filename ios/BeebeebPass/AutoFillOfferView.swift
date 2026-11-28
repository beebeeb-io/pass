import SwiftUI

/// Stub of PI-S01 / PI-S02 (task 48 draws the screen). Ids kept: autofill-offer, autofill-turn-on, autofill-later, autofill-continue.
struct AutoFillOfferView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var status: AutoFillStatus
    var local = false

    private func next() {
        if local { app.localFinishAutoFill() } else { Task { await app.finishOffer() } }
    }

    var body: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            Text("Turn on AutoFill").font(.title.bold())
            Spacer()
            if status.isOn {
                PrimaryButton(title: "Continue", id: "autofill-continue") { next() }
            } else {
                PrimaryButton(title: "Turn on AutoFill", id: "autofill-turn-on") { Task { await status.turnOn() } }
                GlassButton(title: "Later", id: "autofill-later") { next() }
            }
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("autofill-offer"))
    }
}
