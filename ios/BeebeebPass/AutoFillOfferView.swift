import BeebeebWide
import SwiftUI

/// PI-S01 / PI-S01b (account first run, "Step 3 of 3") and, with `local`, PI-S02 / PI-S02b (offline create,
/// step 4 of 6, back to Face ID). Follows `AutoFillStatus.isOn`: off offers Turn on AutoFill and Later, on shows
/// Continue. Ids: autofill-offer, autofill-turn-on, autofill-later, autofill-continue, autofill-back (local).
struct AutoFillOfferView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var status: AutoFillStatus
    @Environment(\.theme) private var t
    var local = false

    private func next() {
        if local { app.localFinishAutoFill() } else { Task { await app.finishOffer() } }
    }

    private var back: (label: String, go: @MainActor () -> Void)? {
        guard local else { return nil }
        return (label: String(localized: "Back to \(Biometry.word)", comment: "VoiceOver: the back button of the AutoFill step"), go: { app.localBackToFaceID() })
    }

    var body: some View {
        ByWindow { blockPage } phone: { phonePage }
            .accessibilityElement(children: .contain).accessibilityIdentifier("autofill-offer")
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: back) {
            if local {
                stepBar.blockPart(.head)
            } else {
                brand.blockPart(.head)
            }
            ring.blockPart(.head).blockCentred()
            heading.blockPart(.head).blockCentred()
            actions
            if !local { footer.blockCentred() }
        }
    }

    private var ring: some View {
        ZStack {
            if status.isOn {
                Circle().stroke(t.green, lineWidth: 3)
            } else {
                Circle().stroke(t.separatorStrong, lineWidth: 3)
                Circle().trim(from: 0.0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
            if status.isOn {
                Image(systemName: "checkmark").font(.title.weight(.regular)).imageScale(.large)
                    .foregroundStyle(t.text).accessibilityHidden(true)
            } else {
                OutlinePencil().stroke(t.text, style: StrokeStyle(lineWidth: 2.5, lineCap: .round, lineJoin: .round))
                    .frame(width: 52, height: 52).accessibilityHidden(true)
            }
        }.frame(width: 112, height: 112).accessibilityHidden(true)
    }

    private var stepBar: some View {
        StepProgress(step: 4, total: 6, name: String(localized: "AutoFill", comment: "Offline setup: name of step 4"))
            .accessibilityIdentifier("step-bar").frame(minHeight: 44).contentShape(Rectangle())
    }

    private var brand: some View {
        Wordmark().frame(maxWidth: .infinity, alignment: .leading).accessibilityHidden(true)
    }

    private var heading: some View {
        VStack(spacing: Space.sm) {
            Text(status.isOn ? "AutoFill is on" : "Fill passwords in Safari\nand other apps")
                .font(.largeTitle.bold()).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            Text(status.isOn
                 ? "Tap a login field in Safari or another app and Pass offers the logins you saved for it."
                 : "Tap a login field and Pass offers your saved logins. Nothing is filled until you pick one.")
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var actions: some View {
        VStack(spacing: 6) {
            if status.isOn {
                PrimaryButton(title: String(localized: "Continue"), id: "autofill-continue") { next() }
            } else {
                PrimaryButton(title: String(localized: "Turn on AutoFill"), id: "autofill-turn-on") { Task { await status.turnOn() } }
                Button("Later") { next() }
                    .font(.headline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(Rectangle())
                    .accessibilityIdentifier("autofill-later")
            }
        }
    }

    private var footer: some View {
        Text("Step 3 of 3", comment: "First run after sign-in: the AutoFill step").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var phoneContent: some View {
        FillOrScroll { VStack(spacing: 0) {
            if local {
                stepBar.padding(.top, Space.md)
            } else {
                brand.padding(.top, Space.xl)
            }
            VStack(spacing: Space.sm) {
                ring.padding(.top, 48).padding(.bottom, local ? 28 : 0)
                heading
            }.padding(.top, Space.lg)
            Spacer(minLength: Space.lg)
            actions
            if !local { footer.padding(.top, 20) }
        }
        .padding(.horizontal, 20).padding(.bottom, 4) }
    }

    private var phonePage: some View {
        Group {
            if local {
                // The step is switched by state, not pushed: a toolbar back button plus a left-edge swipe do the same.
                NavigationStack {
                    phoneContent
                        .overlay(alignment: .leading) {
                            Color.clear.frame(width: 18).contentShape(Rectangle())
                                .gesture(DragGesture(minimumDistance: 24).onEnded {
                                    if $0.translation.width > 60 { app.localBackToFaceID() }
                                })
                        }
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) {
                                Button { app.localBackToFaceID() } label: {
                                    HStack(spacing: Space.xs) { Image(systemName: "chevron.left").accessibilityHidden(true); Text(Biometry.word) }
                                }.accessibilityLabel(Text("Back to \(Biometry.word)", comment: "VoiceOver: the back button of the AutoFill step"))
                                    .accessibilityIdentifier("autofill-back")
                            }
                        }
                }
            } else {
                phoneContent
            }
        }
    }
}

/// The outlined pencil PI-S01 / PI-S02 draw (no outlined pencil exists in SF Symbols): tip lower left, rounded
/// end upper right, one ferrule line. The frame is a square whose side is the pencil's length.
private struct OutlinePencil: Shape {
    func path(in r: CGRect) -> Path {
        // Drawn along the x axis of a unit box (tip left), then turned 45 degrees about the box's centre.
        let h: CGFloat = 0.115   // half the body's thickness
        var p = Path()
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
        p.move(to: pt(0.0, 0.5)); p.addLine(to: pt(0.2, 0.5 - h)); p.addLine(to: pt(1 - h, 0.5 - h))
        p.addArc(center: pt(1 - h, 0.5), radius: h, startAngle: .degrees(-90), endAngle: .degrees(90), clockwise: false)
        p.addLine(to: pt(0.2, 0.5 + h)); p.closeSubpath()
        p.move(to: pt(0.78, 0.5 - h)); p.addLine(to: pt(0.78, 0.5 + h))
        // The round end reaches a little further out than the tip once turned; `shift` puts the bounding box's
        // centre on the frame's centre.
        let shift = 0.1465 * h
        let m = CGAffineTransform(translationX: -0.5, y: -0.5)
            .concatenating(CGAffineTransform(rotationAngle: -.pi / 4))
            .concatenating(CGAffineTransform(translationX: -shift, y: shift))
            .concatenating(CGAffineTransform(scaleX: r.width, y: r.height))
            .concatenating(CGAffineTransform(translationX: r.midX, y: r.midY))
        return p.applying(m)
    }
}
