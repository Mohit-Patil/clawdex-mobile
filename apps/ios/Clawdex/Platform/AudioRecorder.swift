import ClawdexKit
import Foundation
#if canImport(AVFAudio) && canImport(UIKit)
import AVFAudio

/// Records a voice message as mono AAC. Why not SwiftUI alone: recording is AVFAudio's. An actor, because starting and
/// ending an audio session can block for a moment.
actor AudioRecorder: VoiceRecorder {
    static var service: (any VoiceRecorder)? { AudioRecorder() }
    private var recorder: AVAudioRecorder?

    func start() async throws {
        discard()
        guard await AVAudioApplication.requestRecordPermission() else { throw VoiceFailure.permissionDenied }
        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.record)
            try session.setActive(true)
            let file = URL.temporaryDirectory.appending(path: "voice-\(UUID().uuidString).m4a")
            let recorder = try AVAudioRecorder(url: file, settings: [AVFormatIDKey: Int(kAudioFormatMPEG4AAC), AVSampleRateKey: 44_100.0,
                                                                     AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 64_000])
            self.recorder = recorder
            guard recorder.record() else { throw VoiceFailure.unavailable }
        } catch {
            discard()
            throw VoiceFailure.unavailable
        }
    }

    func stop() async throws -> RecordedAudio {
        guard let recorder else { throw VoiceFailure.unavailable }
        recorder.stop()
        defer { discard() }
        // The length comes from the file: a call that interrupted the recording stopped its clock.
        guard let file = try? AVAudioFile(forReading: recorder.url), let data = try? Data(contentsOf: recorder.url) else { throw VoiceFailure.tooShort }
        return RecordedAudio(data: data, seconds: Double(file.length) / file.fileFormat.sampleRate)
    }

    func cancel() async { discard() }

    /// Ends the recording, deletes its file and gives other apps their sound back.
    private func discard() {
        guard let recorder else { return }
        recorder.stop()
        try? FileManager.default.removeItem(at: recorder.url)
        self.recorder = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
#else
enum AudioRecorder {
    static var service: (any VoiceRecorder)? { nil }
}
#endif
