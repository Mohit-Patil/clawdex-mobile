import SwiftUI

// Real iOS 26 API that the Linux type-check stub does not declare yet. This file is compiled only by the Linux check
// (`-D LINUX_TYPECHECK`); on a Mac it is empty, so it can never hide a real error there.
// Rules: one declaration per API, with the same name and types as Apple's SDK; add at the end; never put app code here.
#if LINUX_TYPECHECK
extension EnvironmentValues {
    /// SwiftUI, iOS 13: the least height of a List row. The diff sets it to 1 so that a line can be 20 pt high.
    var defaultMinListRowHeight: CGFloat {
        get { 44 }
        set {}
    }
}
#endif
