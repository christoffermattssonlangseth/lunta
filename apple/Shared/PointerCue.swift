import SwiftUI

extension View {
    /// A control drawn by Lunta (a colour dot, a chip, a card) shows the pointer over it on the iPad,
    /// as the system's own buttons do: a plain button style has no hover effect of its own. (The
    /// keyboard's focus ring comes with the button.) Nothing on the Mac.
    func pointerCue() -> some View {
        #if os(iOS)
        hoverEffect(.highlight)
        #else
        self
        #endif
    }
}
