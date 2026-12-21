/// Declares which component ImageControl's OpenGL context draws into,
/// and the helpers that let the plugin editors' overlays open as desktop windows at the editor's scale.
/// JUCE's OpenGL renderer fills unhinted glyph outlines, which look soft beside Windows' grid-fitted DirectWrite text.
/// On Windows the context therefore covers only the spatial spectrogram,
/// and every other component paints through JUCE's native renderer.
/// A native OpenGL child window covers sibling components,
/// so overlays that can reach over the spectrogram open as desktop windows owned by the host window there.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstdint>

namespace esgrove::plugin_shared
{
/// The component the editor's OpenGL context is attached to.
enum class OpenGLSurface : std::uint8_t {
    editor,
    spectrogram,
};

/// Where an overlay that may cover the spectrogram lives: inside the editor, or in its own desktop window.
enum class OverlayPlacement : std::uint8_t {
    child,
    desktop,
};

#if JUCE_WINDOWS
/// Windows keeps OpenGL to the spectrogram, so the controls get DirectWrite text through Direct2D.
constexpr OpenGLSurface OPENGL_SURFACE {OpenGLSurface::spectrogram};
/// The native OpenGL window over the spectrogram would cover overlays inside the editor.
constexpr OverlayPlacement OVERLAY_PLACEMENT {OverlayPlacement::desktop};
#else
/// macOS keeps one context for the whole editor, which Retina displays draw sharply
/// and which needs no extra windows that floating host panels or AUv3 extensions could hide.
constexpr OpenGLSurface OPENGL_SURFACE {OpenGLSurface::editor};
/// The editor-wide context paints overlays with the rest of the editor.
constexpr OverlayPlacement OVERLAY_PLACEMENT {OverlayPlacement::child};
#endif

[[nodiscard]] juce::Rectangle<int> desktopAreaFor(
    const juce::Component& target,
    juce::Rectangle<int> area,
    float scale
);
[[nodiscard]] float desktopScaleMatching(const juce::Component& window, const juce::Component& target);
}  // namespace esgrove::plugin_shared
