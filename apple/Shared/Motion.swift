import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Reduce Motion (Settings › Accessibility › Motion): what slides in the reader (the bars, the
/// panels beside the text, the find bar, the notes over the page) fades instead, and what is
/// animated only to show a change (a page turn, a jump through the text) happens at once. Fades
/// stay: Apple's guidance keeps them for Reduce Motion, and a view that appears from nothing is
/// harder to follow than one that fades in.
enum Motion {
    /// Reduce Motion is on.
    @MainActor static var reduced: Bool {
        #if os(iOS)
        UIAccessibility.isReduceMotionEnabled
        #else
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        #endif
    }

    /// `animation`, or none with Reduce Motion on (for changes that move things: bars, panels).
    @MainActor static func animation(_ animation: Animation?) -> Animation? { reduced ? nil : animation }

    /// The reading view's flag, `window.__luntaReduceMotion`: with it the page's scripts scroll and
    /// turn pages at once instead of smoothly (their scrollIntoView and luntaGoToPage calls), and the
    /// stylesheet's smooth scrolling is turned off on the page itself. Run at the page's start and
    /// again when the setting changes. The desktop app's page never gets it, so it is as before.
    static let setterJS = """
    window.luntaSetReduceMotion = function(on){
      window.__luntaReduceMotion = !!on;
      document.documentElement.style.scrollBehavior = on ? 'auto' : '';
    };
    """
    @MainActor static var pageJS: String { "window.luntaSetReduceMotion && luntaSetReduceMotion(\(reduced));" }
}

/// `withAnimation`, or the change at once with Reduce Motion on.
@MainActor func withMotion<R>(_ animation: Animation? = .default, _ body: () throws -> R) rethrows -> R {
    try withAnimation(Motion.animation(animation), body)
}

private struct MotionTransition: ViewModifier {
    let transition: AnyTransition
    let reduced: AnyTransition
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func body(content: Content) -> some View { content.transition(reduceMotion ? reduced : transition) }
}

private struct MotionAnimation<V: Equatable>: ViewModifier {
    let animation: Animation?
    let value: V
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func body(content: Content) -> some View { content.animation(reduceMotion ? nil : animation, value: value) }
}

extension View {
    /// `transition`, or `reduced` (a fade) with Reduce Motion on: a bar or panel that slid in fades in.
    func motionTransition(_ transition: AnyTransition, reduced: AnyTransition = .opacity) -> some View {
        modifier(MotionTransition(transition: transition, reduced: reduced))
    }

    /// `.animation(_:value:)`, none with Reduce Motion on (for a change that moves the layout: a
    /// panel beside the text that pushes the text aside).
    func motionAnimation<V: Equatable>(_ animation: Animation?, value: V) -> some View {
        modifier(MotionAnimation(animation: animation, value: value))
    }
}
