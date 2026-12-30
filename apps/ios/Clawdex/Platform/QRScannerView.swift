import ClawdexKit
import SwiftUI
#if canImport(VisionKit) && canImport(UIKit)
import AVFoundation
import UIKit
import Vision
import VisionKit
#endif

/// The camera view that reads QR codes for pairing. It calls `onCode` with each payload it sees; the caller parses it
/// and decides what to do. UI spec: 6.11 Pairing.
/// Why not SwiftUI alone: the system's scanner (VisionKit) is a view controller.
struct QRScannerView: View {
    /// False where scanning cannot work: the simulator or a device without a camera. The pairing screen then opens the
    /// by-hand form. A person who said no to the camera sees here how to allow it.
    static var isAvailable: Bool {
        #if canImport(VisionKit) && canImport(UIKit)
        DataScannerViewController.isSupported
        #else
        false
        #endif
    }

    let onCode: (String) -> Void
    /// "Enter the address by hand", offered when the camera is off.
    let byHand: () -> Void
    @Environment(\.openURL) private var openURL
    /// Nil while iOS asks for the camera.
    @State private var mayScan: Bool? = nil

    var body: some View {
        #if canImport(VisionKit) && canImport(UIKit)
        ZStack {
            switch mayScan {
            case true?: Scanner(onCode: onCode)
            case false?: noCamera
            case nil: Color.clear
            }
        }
        .task {
            let isAllowed = await AVCaptureDevice.requestAccess(for: .video)
            mayScan = isAllowed && DataScannerViewController.isAvailable
        }
        #else
        noCamera
        #endif
    }

    private var noCamera: some View {
        EmptyState(title: "Camera access is off", message: "Allow the camera in Settings, or enter the address by hand.") {
            Button("Open Settings") { if let page = AppLink.settings { openURL(page) } }.buttonStyle(CxButtonStyle())
            Button("Enter the address by hand", action: byHand).buttonStyle(CxButtonStyle(kind: .secondary))
        }
    }
}

#if canImport(VisionKit) && canImport(UIKit)
private struct Scanner: UIViewControllerRepresentable {
    let onCode: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onCode: onCode) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])], isGuidanceEnabled: false)
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        context.coordinator.onCode = onCode
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) { scanner.stopScanning() }

    final class Coordinator: DataScannerViewControllerDelegate {
        var onCode: (String) -> Void
        init(onCode: @escaping (String) -> Void) { self.onCode = onCode }

        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let code) in addedItems { if let text = code.payloadStringValue { onCode(text) } }
        }
    }
}
#endif
