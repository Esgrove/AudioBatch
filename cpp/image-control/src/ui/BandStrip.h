/// Declares BandStrip, the controls of one band in the ImageControl editor:
/// the Mid and Side gain sliders attached to their parameters,
/// the independent Width and Recover sliders, the Solo and Link toggles, and the parameter-attached Pan slider.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ui/ChannelButtons.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/HistoryAttachments.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>

namespace esgrove::image_control
{
/// Smallest height of a band strip that fits its margins, its name and range rows, and its five slider rows, in pixels.
constexpr int BAND_STRIP_MIN_HEIGHT {280};

/// Height of the compact icon and value rows with their gap and margins, in pixels.
constexpr int BAND_STRIP_COMPACT_HEIGHT {50};

/// Height of the independent band correlation row, in pixels.
constexpr int BAND_CORRELATION_HEIGHT {48};

/// Number of sliders of a band strip: Mid, Side, Width, Recover, and Pan.
constexpr std::size_t BAND_SLIDER_COUNT {5};

/// A slider of a band strip or the full-band panel and the parameter it edits, which its context menu offers.
struct ParameterSlider {
    /// The slider, which its strip or panel owns.
    std::reference_wrapper<plugin_shared::ControlSlider> slider;
    /// Id of the parameter the slider is attached to.
    juce::String parameterId;
};

/// The controls of one band.
///
/// Mid and Side trim the source first. Width independently scales the trimmed Side from mono at 0 to double at 2.
/// Recover adds a quadrature-rotated share of removed Side amplitude to Mid below Width 1, even with source Mid off.
/// With Link on, dragging Mid moves only the Side trim by the same amount.
/// Pan moves the band toward the left or right channel after Width and Recover.
/// Solo mutes the bands that are not soloed, unless no band or every band is soloed.
/// All processing controls attach to host parameters. Link is an editor-only setting.
class BandStrip final : public juce::Component
{
public:
    BandStrip(
        juce::AudioProcessorValueTreeState& parameters,
        juce::ValueTree& editorState,
        std::size_t band,
        plugin_shared::ParameterHistory& history
    );

    ~BandStrip() override;

    BandStrip(const BandStrip&) = delete;
    BandStrip(BandStrip&&) = delete;
    BandStrip& operator=(const BandStrip&) = delete;
    BandStrip& operator=(BandStrip&&) = delete;

    [[nodiscard]] std::array<plugin_shared::ChannelButton*, 3> getChannelButtons() noexcept;
    [[nodiscard]] std::array<ParameterSlider, BAND_SLIDER_COUNT> getParameterSliders();
    [[nodiscard]] juce::Button& getSoloButton() noexcept;
    [[nodiscard]] bool canFitInlineRange();
    void discardPendingEdits();
    void setCompact(bool compact);
    void setHeaderDisclosureInset(int inset);
    void setRangeOnSecondRow(bool secondRow);
    void setRangeText(const juce::String& text);

    void lookAndFeelChanged() override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void configureSlider(plugin_shared::ControlSlider& slider, juce::Label& label, const juce::String& text);

    /// Label above the Mid slider.
    juce::Label midLabel;
    /// The band name.
    juce::Label nameLabel;
    /// Label above the Pan slider.
    juce::Label panLabel;
    /// The band's frequency range.
    juce::Label rangeLabel;
    /// Label above the Recover slider.
    juce::Label recoverLabel;

    /// Label above the Side slider.
    juce::Label sideLabel;
    /// Label above the Width slider.
    juce::Label widthLabel;

    /// The band's mid gain in dB.
    plugin_shared::ControlSlider midSlider;
    /// The band's pan, from fully left to fully right.
    plugin_shared::ControlSlider panSlider;
    /// Percentage of removed Side amplitude added to Mid through the quadrature path while narrowing.
    plugin_shared::ControlSlider recoverSlider;
    /// The band's side gain in dB.
    plugin_shared::ControlSlider sideSlider;
    /// Independent side multiplier after the source trims.
    plugin_shared::ControlSlider widthSlider;

    /// Stereo channel switches above the Mid slider.
    plugin_shared::ChannelButtons channels;
    /// Solos the band: toggles its solo parameter, shown as headphones.
    juce::DrawableButton soloButton {"Solo", juce::DrawableButton::ImageFitted};
    /// Keeps Side moving with Mid while Mid is dragged.
    juce::ToggleButton linkButton {"Link"};

    /// Binds the Mid slider to its parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> midAttachment;
    /// Binds the Pan slider to its parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> panAttachment;
    /// Binds Recover directly to its percentage parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> recoverAttachment;
    /// Binds the Side slider to its parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> sideAttachment;
    /// Binds Width directly to its independent parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> widthAttachment;
    /// Binds the Solo button to its parameter.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> soloAttachment;

    /// Side gain parameter, owned by the parameter tree, which linked Mid gestures change.
    juce::RangedAudioParameter& sideParameter;

    /// Processor-owned local history, which outlives this strip.
    plugin_shared::ParameterHistory& history;
    /// Stable Side identity for capture before a linked write.
    juce::String sideId;
    /// Band of this strip, from the lowest, which names the parameters of its sliders.
    std::size_t bandIndex {0};
    /// Host-state generation when the Mid gesture started.
    std::uint64_t linkedGeneration {0};

    /// Mid gain in dB when the current Mid drag started, for Link.
    double linkedMidStart {0.0};
    /// Side gain in dB when the current Mid drag started, for Link.
    double linkedSideStart {0.0};
    /// Whether the user is dragging Mid, so only their own drags move Side through Link, not automation.
    bool draggingMid {false};
    /// Whether Mid owns the extra frame that keeps linked Side edits in the same local command.
    bool linkedHistoryEditing {false};
    /// Whether the current Mid gesture opened a matching Side gesture, captured before Link can change.
    bool linkedSideGesture {false};
    /// Whether the strip shows just the icons and the editable Mid, Side, Width, and Pan values.
    bool compact {false};
    /// Editor-wide heading decision keeps every range on a second row whenever any band needs it.
    bool rangeOnSecondRow {false};
    /// Space in the final band's full heading reserved for the editor's controls disclosure.
    int headerDisclosureInset {0};
};
}  // namespace esgrove::image_control
