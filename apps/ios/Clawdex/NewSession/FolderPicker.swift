import ClawdexKit
import SwiftUI

/// The folder picker, pushed inside New session by "Other folder…". UI spec: 6.26 Folder picker and Clone.
struct FolderPickerScreen: View {
    let store: ComputerStore
    /// The folder the list opens in; nil: where the bridge starts.
    let start: String?
    /// "Use this folder", and the folder a clone made. The caller goes back to New session with it.
    let onChoose: (String) -> Void

    var body: some View {
        // Seam body. The folder picker piece draws the list, its states and the bottom bar.
        Text(start ?? store.computer.name).navigationTitle("Choose a folder").toolbarTitleDisplayMode(.inline)
    }
}

/// Clone a repository into the folder the picker shows. Pushed after the folder picker. UI spec: 6.26.
struct CloneScreen: View {
    let store: ComputerStore
    /// The folder the repository is cloned into; nil: where the bridge starts.
    let parent: String?
    /// Called with the new folder's path when the clone worked.
    let onCloned: (String) -> Void

    var body: some View {
        // Seam body. The folder picker piece draws the two fields, the button and its states.
        Text(parent ?? store.computer.name).navigationTitle("Clone a repository").toolbarTitleDisplayMode(.inline)
    }
}
