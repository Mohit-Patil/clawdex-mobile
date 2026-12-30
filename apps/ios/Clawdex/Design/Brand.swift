import ClawdexKit
import SwiftUI

/// The Clawdex mark: a ring with a wedge cut on the right. Inner radius 0.587 of the outer, cut 35 degrees each side.
nonisolated struct ClawdexMark: Shape {
    func path(in rect: CGRect) -> Path {
        let outer = min(rect.width, rect.height) / 2
        let center = CGPoint(x: rect.midX, y: rect.midY)
        var path = Path()
        path.addArc(center: center, radius: outer, startAngle: .degrees(35), endAngle: .degrees(-35), clockwise: false)
        path.addArc(center: center, radius: outer * 0.587, startAngle: .degrees(-35), endAngle: .degrees(35), clockwise: true)
        path.closeSubpath()
        return path
    }
}

/// The running indicator: a circle with a 70 degree gap that turns once every 1.1 s.
/// Reduce Motion: it stands still and breathes. `turning == false` draws it still (the "Waiting for you" fold).
struct CxRing: View {
    var turning = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.cx) private var cx
    @State private var phase = false

    var body: some View {
        GeometryReader { proxy in
            let side = min(proxy.size.width, proxy.size.height)
            Circle()
                .trim(from: 0, to: 290.0 / 360.0)
                .stroke(cx.running, style: StrokeStyle(lineWidth: side * 0.108, lineCap: .round))
                .padding(side * 0.054)
                // Only these two are animated: `animation(_:value:)` would also catch the ring's place, and move it there and back for ever.
                .animation(turning ? (reduceMotion ? .easeInOut(duration: Motion.shimmer).repeatForever(autoreverses: true) : .linear(duration: Motion.ringTurn).repeatForever(autoreverses: false)) : nil) {
                    $0.rotationEffect(.degrees(turning && !reduceMotion && phase ? 360 : 0))
                        .opacity(turning && reduceMotion && phase ? 0.5 : 1)
                }
        }
        .onAppear { phase = true }
        .accessibilityHidden(true)
    }
}
