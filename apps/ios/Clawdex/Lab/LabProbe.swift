#if DEBUG
import ClawdexKit
import SwiftUI
import UIKit

/// An empty view behind each `Text`: tells the probe where the text is, whatever container it is in.
struct LabMark: UIViewRepresentable {
    let id: String
    final class Mark: UIView { var id = "" }
    func makeUIView(context: Context) -> Mark { let v = Mark(); v.isUserInteractionEnabled = false; LabProbe.shared.marks.add(v); return v }
    func updateUIView(_ view: Mark, context: Context) { view.id = id }
}

/// Sees every touch in the window and never takes one.
final class LabFinger: UIGestureRecognizer {
    var y: Double?, downAt: Double?
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { y = touches.first.map { Double($0.location(in: nil).y) }; downAt = CACurrentMediaTime() }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) { y = touches.first.map { Double($0.location(in: nil).y) } }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { y = nil; state = .failed }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { y = nil; state = .failed }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }
    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
}

/// Once per frame, after the commit: where is the text on the glass, where is the finger. The UI test gives the commands
/// (Darwin notifications) and reads the answers from the file `LAB_LOG`.
final class LabProbe: NSObject {
    static let shared = LabProbe()
    struct Spot { var y: Double, h: Double }
    struct Frame {
        var t: Double, spots: [String: Spot] = [:], top = 0.0, bottom = 0.0, finger: Double? = nil
        var isTouching = false, isDragging = false, isCoasting = false, words = 0
        /// How far the end of the last text is below the top of the composer. nil: the last text does not exist right now.
        var distance: Double? = nil
        func inView(_ s: Spot) -> Bool { s.y + s.h > top + 1 && s.y < bottom }
        var first: (id: String, spot: Spot)? { spots.filter { inView($0.value) }.min { $0.value.y < $1.value.y }.map { ($0.key, $0.value) } }
    }
    let marks = NSHashTable<LabMark.Mark>.weakObjects()
    let finger = LabFinger()
    /// A container may count something of its own here.
    var notes: [String: Int] = [:]
    private var link: UIUpdateLink?, frames: [Frame] = [], isRecording = false, last = Frame(t: 0)
    private var openedAt: Double?, emptyMemory = 0.0, latestAt: [Double] = []
    private var before: Frame?, travel: (() -> Void)?

    // MARK: Measuring

    static func memory() -> Double {
        var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        _ = withUnsafeMutablePointer(to: &info) { p in p.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
        return Double(info.phys_footprint) / 1_048_576
    }
    static func work() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }
    private var window: UIWindow? { UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow } }
    private weak var found: UIScrollView?
    var scroll: UIScrollView? {
        if let found, found.window != nil { return found }
        func all(_ v: UIView) -> [UIScrollView] { ((v as? UIScrollView).map { [$0] } ?? []) + v.subviews.flatMap(all) }
        found = window.map(all)?.filter { !($0 is UITextView) && $0.bounds.height > 200 }.max { $0.contentSize.height < $1.contentSize.height }
        return found
    }
    /// Where a layer is on the glass right now, animations included.
    private func spot(_ view: UIView, _ root: CALayer) -> Spot? {
        var up: UIView? = view
        while let v = up { if v.isHidden { return nil }; up = v.superview }
        let layer = view.layer.presentation() ?? view.layer, r = layer.convert(layer.bounds, to: root)
        return Spot(y: r.minY, h: r.height)
    }
    private func look(_ t: Double) -> Frame {
        var f = Frame(t: t)
        guard let window else { return f }
        let root = window.layer.presentation() ?? window.layer
        for m in marks.allObjects where m.window === window { if let s = spot(m, root) { f.spots[m.id] = s } }
        f.top = f.spots.removeValue(forKey: "top")?.y ?? 0; f.bottom = f.spots.removeValue(forKey: "composer")?.y ?? window.bounds.height
        f.finger = finger.y; f.words = LabData.shared.words
        if let s = scroll { f.isTouching = s.isTracking; f.isDragging = s.isDragging && s.isTracking; f.isCoasting = s.isDecelerating }
        f.distance = f.spots["x-299/\(LabData.shared.rows.last!.blocks.count - 1)"].map { $0.y + $0.h - f.bottom }
        return f
    }
    private func tick(_ t: Double) {
        guard isRecording || openedAt != nil else { return }
        last = look(t)
        if let o = openedAt, last.spots.values.contains(where: last.inView) { say("part=1 rows_on_screen=\(ms(CACurrentMediaTime() - o)) distance_then=\(pt(last.distance))"); openedAt = nil }
        if isRecording { frames.append(last) }
    }

    /// How far the visible text moved between two frames: the middle value over all blocks that were or are in view. nil: no block survived.
    static func shift(_ a: Frame, _ b: Frame) -> Double? {
        var same: [Double] = [], any: [Double] = []
        for (id, s) in a.spots { guard let n = b.spots[id] else { continue }
            if abs(n.h - s.h) < 0.5, a.inView(s) || b.inView(n) { same.append(n.y - s.y) }
            any.append(n.y - s.y) }
        let all = (same.isEmpty ? any : same).sorted()
        return all.isEmpty ? nil : all[all.count / 2]
    }

    // MARK: Answers

    private func pt(_ d: Double?) -> String { d.map { String(format: "%.1f", $0) } ?? "gone" }
    private func ms(_ s: Double) -> String { String(format: "%.0fms", s * 1000) }
    private func late() -> String { let g = zip(frames.dropFirst(), frames).map { $0.t - $1.t }; return "frames=\(frames.count) late=\(g.filter { $0 > 0.025 }.count) longest=\(ms(g.max() ?? 0))" }
    func say(_ text: String) {
        let line = "LAB v=\(Lab.variant ?? "?") " + text + "\n"
        print(line, terminator: "")
        guard let path = Lab.log else { return }
        if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(Data(line.utf8)); try? h.close() } else { try? line.write(toFile: path, atomically: false, encoding: .utf8) }
    }
    private func pause(_ s: Double) async { try? await Task.sleep(for: .seconds(s)) }
    private func record() { frames = []; isRecording = true }
    private func now() -> Frame { look(CACurrentMediaTime()) }

    func start() {
        guard link == nil, let window else { return }
        window.addGestureRecognizer(finger); finger.cancelsTouchesInView = false; finger.delaysTouchesEnded = false
        let link = UIUpdateLink(view: window)
        link.addAction(to: .beforeCADisplayLinkDispatch) { [weak self] _, _ in self?.travel?() }
        link.addAction(to: .afterCATransactionCommit) { [weak self] _, info in self?.tick(info.modelTime) }
        link.requiresContinuousUpdates = true; link.isEnabled = true; self.link = link
        for name in ["open", "still", "keyboard", "words", "travel", "start", "drags", "swipes", "latest", "insert", "turn", "turned", "back", "look"] {
            CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), nil, { _, _, name, _, _ in
                let command = (name?.rawValue as String? ?? "").replacingOccurrences(of: "clawdex.lab.", with: "")
                DispatchQueue.main.async { MainActor.assumeIsolated { _ = Task { await LabProbe.shared.run(command) } } }
            }, "clawdex.lab.\(name)" as CFString, nil, .deliverImmediately)
        }
        for (name, text) in [(UIResponder.keyboardDidHideNotification, "gone"), (UIResponder.keyboardDidShowNotification, "up")] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in MainActor.assumeIsolated { LabProbe.shared.say("keyboard=\(text)") } }
        }
        say("ready")
    }

    private func run(_ command: String) async {
        let data = LabData.shared
        switch command {
        case "open": // 1
            emptyMemory = Self.memory(); if Lab.grows { data.grow(true) }
            openedAt = CACurrentMediaTime(); data.path = ["thread"]
            await pause(2)
            say("part=1 grow=\(Lab.grows) distance_2s=\(pt(now().distance))"); say("part=9 opened=\(String(format: "%.1f", Self.memory() - emptyMemory))MB")
            if Lab.grows { // 2 while text grows, 8 at the end
                record(); await pause(5); isRecording = false; ends("grow")
                await words("pinned")
            }
            say("list_open")
        case "start": record(); say("started")
        case "keyboard": isRecording = false; ends("keyboard")
        case "words": await words("away")
        case "still": data.grow(false); say("still")
        case "drags": isRecording = false; drags()
        case "swipes": isRecording = false; swipes()
        case "latest": await latest()
        case "insert": await insert()
        case "turn": before = now(); say("before first=\(name(before!))")
        case "turned": turned("there")
        case "back": turned("back")
        case "travel": toTopAndBack()
        case "look": let f = now(); say("look first=\(name(f)) distance=\(pt(f.distance)) offset=\(pt(scroll.map { Double($0.contentOffset.y) })) notes=\(notes)")
        default: break
        }
    }
    private func name(_ f: Frame) -> String { f.first.map { "\($0.id)@\(pt($0.spot.y - f.top))/\(pt($0.spot.h))" } ?? "none" }

    /// 2: the largest distance to the end in any frame.
    private func ends(_ what: String) {
        let d = frames.map(\.distance), far = d.compactMap { $0 }.max { abs($0) < abs($1) }
        say("part=2 \(what) worst=\(pt(far)) over2=\(d.filter { abs($0 ?? 99) > 2 }.count) gone=\(d.filter { $0 == nil }.count) at_end=\(pt(frames.last?.distance)) \(late())")
    }
    /// 8: words that reach the screen in 5 s, and the main thread's time for them (minus 3 s without text).
    private func words(_ place: String) async {
        let data = LabData.shared
        record(); let first = data.words, t0 = CACurrentMediaTime(), w0 = Self.work(), start = now()
        await pause(5)
        let n = data.words - first, t = CACurrentMediaTime() - t0, w = Self.work() - w0; isRecording = false
        let steps = zip(frames.dropFirst(), frames).filter { $0.words != $1.words }.count, lateness = late(), moved = Self.shift(start, now())
        data.grow(false); await pause(0.3)
        record(); let t1 = CACurrentMediaTime(), w1 = Self.work(); await pause(3)
        let idle = (Self.work() - w1) / (CACurrentMediaTime() - t1); isRecording = false
        data.grow(true)
        say("part=8 \(place) words_per_s=\(String(format: "%.1f", Double(n) / t)) screen_updates_per_s=\(String(format: "%.1f", Double(steps) / t)) main_ms_per_word=\(String(format: "%.2f", (w - idle * t) * 1000 / Double(max(n, 1)))) text_moved=\(place == "away" ? pt(moved) : "-") \(lateness)")
    }

    /// 3: how far the text is from where the finger took it, per drag, counted from the first frame of the drag.
    private func drags() {
        var worst: [Double] = [], ends: [Double] = [], loose = 0.0, lost = 0, off = 0.0, peak = 0.0, isIn = false
        for (a, b) in zip(frames, frames.dropFirst()) {
            let s = Self.shift(a, b)
            if s == nil { lost += 1 }
            if b.isDragging, !isIn { isIn = true; off = 0; peak = 0; continue }
            if b.isDragging, let y = b.finger, let x = a.finger { off += (s ?? 0) - (y - x); if abs(off) > abs(peak) { peak = off } }
            if !b.isDragging, isIn { isIn = false; worst.append(peak); ends.append(off) }
            if !b.isTouching, !a.isTouching, !worst.isEmpty { loose = max(loose, abs(s ?? 0)) }
        }
        say("part=3 drags=\(worst.count) largest_error=\(pt(worst.max { abs($0) < abs($1) })) after_first=\(pt(worst.dropFirst().max { abs($0) < abs($1) })) moved_without_finger=\(pt(loose)) lost=\(lost) each=\(worst.map(pt).joined(separator: ",")) first=\(name(last)) \(late())")
    }
    /// 4: frames in which the text moves against the finger, or further than its speed explains.
    private func swipes() {
        var against: [Double] = [], jumps: [Double] = [], still: [Double] = [], lost = 0, events: [String] = [], speeds: [Double] = [], speed = 0.0, coasted = 0
        let start = frames.first?.t ?? 0
        for (a, b) in zip(frames, frames.dropFirst()) {
            let dt = max(b.t - a.t, 0.004)
            guard let s = Self.shift(a, b) else { lost += 1; if events.count < 25 { events.append(String(format: "%.2fs:lost", b.t - start)) }; speed = 0; continue }
            func event(_ why: String, _ limit: Double) { if events.count < 25 { events.append(String(format: "%.2fs:%@%+.0f(limit %.0f)%@", b.t - start, why, s, limit, b.isTouching ? "finger" : b.isCoasting ? "coast" : "idle")) } }
            if let y = b.finger, let x = a.finger, b.isDragging { speeds.append((y - x) / dt); coasted = 0 } else if b.isCoasting { coasted += 1 }
            let push = max(speeds.suffix(8).max() ?? 0, 0)
            if b.isDragging || b.isTouching || b.isCoasting || a.isCoasting || a.isTouching {
                let limit = (b.isTouching ? push : coasted <= 4 ? max(push * 1.3, speed) : speed) * dt * 1.25 + 10
                if s < -2 { against.append(s); event("against", 0) } else if s > limit { jumps.append(s - limit); event("jump", limit) }
            } else if abs(s) > 2 { still.append(s); event("idle", 0) }
            speed = min(max(s / dt, 0), max(speed, push * 1.3))
            if !b.isTouching, !b.isCoasting { speeds = []; speed = 0 }
        }
        say("part=4 against=\(against.count) worst_against=\(pt(against.min() ?? 0)) sum_against=\(pt(against.reduce(0, +))) jumps=\(jumps.count) worst_jump=\(pt(jumps.max() ?? 0)) moved_at_rest=\(still.count) worst_rest=\(pt(still.max { abs($0) < abs($1) } ?? 0)) lost=\(lost) first=\(name(last)) \(late())")
        if !events.isEmpty { say("part=4 events " + events.joined(separator: " ")) }
    }

    /// 5: did the button's action run, how long after the touch, and where is the list then.
    func latestRan() { latestAt.append(CACurrentMediaTime()) }
    private func latest() async {
        latestAt = []; finger.downAt = nil; let from = now()
        say("armed first=\(name(from)) distance=\(pt(from.distance))")
        for _ in 0..<100 { if finger.downAt != nil { break }; await pause(0.1) }
        guard let down = finger.downAt else { say("part=5 no_touch_seen"); return }
        await pause(1); let one = now(); await pause(2); let three = now()
        say("part=5 action_ran=\(latestAt.count) after=\(latestAt.first.map { ms($0 - down) } ?? "never") distance_1s=\(pt(one.distance)) distance_3s=\(pt(three.distance)) from=\(name(from))")
    }

    /// 6: 100 rows come in above. How far does the first block in view move, in any frame and in the end.
    private func insert() async {
        record(); await pause(0.2)
        let from = now(); guard let first = from.first else { say("part=6 nothing_in_view"); return }
        frames = []; LabData.shared.insertAbove(); await pause(2.5); isRecording = false
        let moves = frames.map { f in f.spots[first.id].map { ($0.y - f.top) - (first.spot.y - from.top) } }
        say("part=6 moved=\(pt(moves.last ?? nil)) worst_frame=\(pt(moves.compactMap { $0 }.max { abs($0) < abs($1) })) bad_frames=\(moves.filter { abs($0 ?? 999) > 2 }.count) gone_frames=\(moves.filter { $0 == nil }.count) was=\(name(from)) now=\(name(last)) \(late())")
    }
    /// 7: after the turn there and after the turn back. `moved` in points of the block that was first in view.
    private func turned(_ where_: String) {
        guard let before, let was = before.first else { return }
        let f = now(), s = f.spots[was.id]
        say("part=7 \(where_) moved=\(pt(s.map { ($0.y - f.top) - (was.spot.y - before.top) })) was=\(name(before)) now=\(name(f)) distance=\(pt(f.distance))")
    }
    /// 9: 100 points a frame to the top, a second there, and back. `stuck`: a second without getting nearer; then 1,000 points at once.
    private func toTopAndBack() {
        var rest = 0, isBack = false, best = Double.infinity, waited = 0, stuck = 0; let t0 = CACurrentMediaTime(); record()
        travel = { [self] in
            guard let v = scroll else { return }
            if frames.count > 1 { frames[frames.count - 2].spots = [:] } // only the times are needed here
            let top = -v.adjustedContentInset.top, end = v.contentSize.height + v.adjustedContentInset.bottom - v.bounds.height
            let goal = isBack ? end : top, y = v.contentOffset.y
            if abs(y - goal) < best - 1 { best = abs(y - goal); waited = 0 } else { waited += 1 }
            let step = waited > 60 && rest == 0 ? 1000.0 : 100.0
            if step == 1000 { stuck += 1; waited = 0; best = .infinity; if stuck <= 5 { say("part=9 stuck offset=\(pt(y)) size=\(pt(v.contentSize.height)) first=\(name(now()))") } }
            if abs(y - goal) < 1 { rest += 1 } else { rest = 0; v.contentOffset.y = isBack ? min(end, y + step) : max(top, y - step) }
            guard rest > 60 else { return }
            rest = 0; best = .infinity; waited = 0
            say("part=9 \(isBack ? "back_at_end" : "at_top")=\(String(format: "%.1f", Self.memory() - emptyMemory))MB stuck=\(stuck) first=\(name(now())) distance=\(pt(now().distance)) after=\(String(format: "%.1f", CACurrentMediaTime() - t0))s \(late())")
            if isBack { travel = nil; isRecording = false; say("travelled") }
            isBack = true
        }
    }
}
#endif
