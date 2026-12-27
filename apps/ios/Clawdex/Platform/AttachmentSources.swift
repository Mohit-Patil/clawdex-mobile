import ClawdexKit
import SwiftUI
#if canImport(PhotosUI) && canImport(UIKit)
import AVFoundation
import PhotosUI
import UIKit
import UniformTypeIdentifiers
#endif

/// Where an attachment from the phone comes from: the composer's plus menu offers one entry per case.
enum AttachmentSource: String, CaseIterable, Identifiable {
    case photos, camera, files
    var id: String { rawValue }
}

extension View {
    /// Presents the system's picker for `source` while it is not nil and sets it back to nil when the picker closes.
    /// What was picked arrives as `DraftAttachment`s with their bytes: files as they are; images through
    /// `ImageRules.plan` (kept, or re-encoded as JPEG). A pick that cannot be read calls `onFailure` with the sentence to show.
    /// Why not SwiftUI alone: camera capture exists only in UIKit.
    func attachmentPicker(_ source: Binding<AttachmentSource?>, onPick: @escaping ([DraftAttachment]) -> Void,
                          onFailure: @escaping (String) -> Void = { _ in }) -> some View {
        #if canImport(PhotosUI) && canImport(UIKit)
        modifier(AttachmentPicker(source: source, onPick: onPick, onFailure: onFailure))
        #else
        self
        #endif
    }
}

#if canImport(PhotosUI) && canImport(UIKit)
private struct AttachmentPicker: ViewModifier {
    @Binding var source: AttachmentSource?
    let onPick: ([DraftAttachment]) -> Void
    let onFailure: (String) -> Void
    @State private var photos: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(isPresented: shows(.photos), selection: $photos, maxSelectionCount: ComposerRules.maxAttachments, selectionBehavior: .ordered, matching: .images)
            .onChange(of: photos) { _, picked in
                guard !picked.isEmpty else { return }
                photos = []
                Task { await takePhotos(picked, onPick: onPick, onFailure: onFailure) }
            }
            .fileImporter(isPresented: shows(.files), allowedContentTypes: [.data], allowsMultipleSelection: true) { result in
                switch result {
                case .success(let files): Task { await take(files) }
                case .failure: onFailure(Wording.cannotRead("The file"))
                }
            }
            .background { Camera(isPresented: shows(.camera), onPhoto: { photo in Task { await take(photo) } }, onFailure: onFailure) }
    }

    private func shows(_ kind: AttachmentSource) -> Binding<Bool> {
        Binding(get: { source == kind }, set: { if !$0, source == kind { source = nil } })
    }

    private func take(_ photo: UIImage) async {
        guard let data = await PickedFiles.bytes(of: photo), let attachment = await PickedFiles.image(data, type: .jpeg, name: "Photo") else {
            return onFailure(Wording.cannotRead("Photo"))
        }
        onPick([attachment])
    }

    private func take(_ files: [URL]) async {
        for file in files {
            switch await PickedFiles.file(file) {
            case .success(let attachment): onPick([attachment])
            case .failure(let refusal): onFailure(refusal.sentence)
            }
        }
    }
}

private func takePhotos(_ picked: [PhotosPickerItem], onPick: ([DraftAttachment]) -> Void, onFailure: (String) -> Void) async {
    for (index, item) in picked.enumerated() {
        let type = item.supportedContentTypes.first { $0.conforms(to: .image) } ?? .image, name = picked.count == 1 ? "Photo" : "Photo \(index + 1)"
        guard let data = try? await item.loadTransferable(type: Data.self), let photo = await PickedFiles.image(data, type: type, name: name) else {
            onFailure(Wording.cannotRead(name))
            continue
        }
        onPick([photo])
    }
}

/// The newest photos in one row, to pick from at once, and below it "Add 2 photos". The system draws the row, so the app
/// needs no access to the library.
struct PhotoStrip: View {
    /// How many more a message can carry.
    let limit: Int
    let onStart: () -> Void
    let onPick: ([DraftAttachment]) -> Void
    let onFailure: (String) -> Void
    @State private var picked: [PhotosPickerItem] = []
    /// The photos are read: one that lies in iCloud takes a moment.
    @State private var isReading = false

    var body: some View {
        VStack(spacing: Space.x12) {
            PhotosPicker(selection: $picked, maxSelectionCount: limit, selectionBehavior: .continuousAndOrdered, matching: .images) { Text("Photos") }
                .photosPickerStyle(.compact)
                .photosPickerDisabledCapabilities([.search, .collectionNavigation, .stagingArea, .selectionActions])
                .photosPickerAccessoryVisibility(.hidden)
                .frame(height: 120)
            if !picked.isEmpty {
                Button(picked.count == 1 ? "Add photo" : "Add \(picked.count) photos") {
                    onStart()
                    isReading = true
                    Task {
                        // Handed over together: the sheet closes with the first ones.
                        var photos: [DraftAttachment] = []
                        await takePhotos(picked, onPick: { photos += $0 }, onFailure: onFailure)
                        isReading = false
                        picked = []
                        if !photos.isEmpty { onPick(photos) }
                    }
                }
                .disabled(isReading)
                .buttonStyle(CxButtonStyle(kind: .primary))
                .padding(.horizontal, Space.page)
            }
        }
    }
}

/// Reading what was picked, away from the main thread.
private nonisolated enum PickedFiles {
    struct Refusal: Error { var sentence: String }

    @concurrent static func image(_ data: Data, type: UTType, name: String) async -> DraftAttachment? {
        guard let size = PlatformImage.pixelSize(of: data) else { return nil }
        let mime = type.preferredMIMEType ?? "image/heic", id = UUID().uuidString.lowercased()
        switch ImageRules.plan(mimeType: mime, width: size.width, height: size.height, bytes: data.count) {
        case .keep:
            return DraftAttachment(id: id, kind: .image, name: "\(name).\(type.preferredFilenameExtension ?? "png")", mimeType: mime, data: data)
        case .jpeg(let maxPixel, let quality):
            guard let jpeg = await PlatformImage.jpeg(from: data, maxPixel: maxPixel, quality: quality) else { return nil }
            return DraftAttachment(id: id, kind: .image, name: "\(name).jpg", mimeType: "image/jpeg", data: jpeg)
        }
    }

    @concurrent static func bytes(of photo: UIImage) async -> Data? { photo.jpegData(compressionQuality: 0.95) }

    /// The size is checked before the bytes are read: a film would not fit into memory.
    @concurrent static func file(_ file: URL) async -> Result<DraftAttachment, Refusal> {
        let isOpen = file.startAccessingSecurityScopedResource(), name = file.lastPathComponent
        defer { if isOpen { file.stopAccessingSecurityScopedResource() } }
        let facts = try? file.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
        if let bytes = facts?.fileSize, bytes > Outbox.maxAttachmentBytes { return .failure(Refusal(sentence: Wording.tooLarge(name))) }
        guard let data = try? Data(contentsOf: file) else { return .failure(Refusal(sentence: Wording.cannotRead(name))) }
        return .success(DraftAttachment(id: UUID().uuidString.lowercased(), kind: .file, name: name,
                                        mimeType: facts?.contentType?.preferredMIMEType ?? "application/octet-stream", data: data))
    }
}

/// Puts the system's camera over the screen while `isPresented`. An empty view that owns the presentation.
private struct Camera: UIViewControllerRepresentable {
    @Binding var isPresented: Bool
    let onPhoto: (UIImage) -> Void
    let onFailure: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeUIViewController(context: Context) -> UIViewController { UIViewController() }

    func updateUIViewController(_ host: UIViewController, context: Context) {
        let coordinator = context.coordinator
        coordinator.camera = self
        guard isPresented, !coordinator.isUp else { return }
        coordinator.isUp = true
        // After this update: presenting and writing state are not allowed inside it.
        Task {
            let isOff = [.denied, .restricted].contains(AVCaptureDevice.authorizationStatus(for: .video))
            guard !isOff, UIImagePickerController.isSourceTypeAvailable(.camera) else {
                coordinator.close()
                return onFailure(isOff ? Wording.cameraIsOff : Wording.noCamera)
            }
            let picker = UIImagePickerController()
            picker.sourceType = .camera
            picker.delegate = coordinator
            picker.modalPresentationStyle = .fullScreen
            host.present(picker, animated: true)
        }
    }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        var camera: Camera
        var isUp = false
        init(_ camera: Camera) { self.camera = camera }

        func close() {
            isUp = false
            camera.isPresented = false
        }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            picker.dismiss(animated: true)
            close()
            if let photo = info[.originalImage] as? UIImage { camera.onPhoto(photo) }
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            picker.dismiss(animated: true)
            close()
        }
    }
}
#endif
