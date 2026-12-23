/// Declares MeterDisplayTestAccess,
/// which drives the editor's meter, history, and peak displays with injected elapsed time for the history lane
/// and full-band panel tests.

#pragma once

#include "ImageControlEditor.h"
#include "ui/StereoHistory.h"

#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::image_control::test
{
/// Reaches the editor's history and its meter update without a display refresh or particle renderer.
struct MeterDisplayTestAccess {
    /// Selects the real editor under observation.
    explicit MeterDisplayTestAccess(ImageControlEditor& observed) : editor(observed) {}

    /// Leaves component destruction to the observed editor.
    ~MeterDisplayTestAccess() = default;

    MeterDisplayTestAccess(const MeterDisplayTestAccess&) = delete;
    MeterDisplayTestAccess(MeterDisplayTestAccess&&) = delete;
    MeterDisplayTestAccess& operator=(const MeterDisplayTestAccess&) = delete;
    MeterDisplayTestAccess& operator=(MeterDisplayTestAccess&&) = delete;

    /// Reads the editor-owned history the lanes draw.
    [[nodiscard]] const StereoHistory& history() const
    {
        return editor.stereoHistory;
    }

    /// Detaches graphics and VBlank, so the test drives every refresh itself.
    void disableDisplayCallbacks()
    {
        editor.spectrogramRenderer.detach();
        editor.vblankAttachment = juce::VBlankAttachment {};
    }

    /// Applies settings and feeds the meters, lanes, and panel as one display refresh does.
    void refresh(const double elapsed)
    {
        editor.applyViewSettings();
        editor.updateMeterDisplays(elapsed);
    }

    /// Editor under observation, which outlives this accessor.
    ImageControlEditor& editor;
};
}  // namespace esgrove::image_control::test
