/// Declares FullBandPanel,
/// the collapsible right-side inspector for the full-band Mid, Side, and Width stage with the shared Mid
/// and Side peak meters of the final output and their dB scale.
/// Collapsed, the panel is a narrow rail with a chevron and two small live peak meters on a shared scale.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "ui/BandStrip.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
class ParameterHistory;
}  // namespace esgrove::plugin_shared

namespace esgrove::image_control
{
/// Width of the open full-band panel, in pixels.
constexpr int FULL_BAND_PANEL_WIDTH {260};
/// Width of the collapsed full-band rail, which fits two captioned meters around a numbered scale, in pixels.
constexpr int FULL_BAND_RAIL_WIDTH {44};
/// Smallest height that fits the panel's title, captioned sliders, and peak meters with their scale,
/// in pixels.
constexpr int FULL_BAND_PANEL_MIN_HEIGHT {238};
/// Tallest history lane of the panel while the height it leaves fits the vertical peak meters, in pixels.
constexpr int FULL_BAND_HISTORY_MAX_HEIGHT {140};
/// Smallest height the vertical peak meters take, with their captions and readouts, in pixels.
constexpr int FULL_BAND_VERTICAL_METERS_MIN_HEIGHT {140};
/// Number of sliders of the full-band panel: Mid, Side, and Width.
constexpr std::size_t FULL_BAND_SLIDER_COUNT {3};
/// Number of peak meters of the full-band panel: Mid and Side of the open panel and of the rail.
constexpr std::size_t FULL_BAND_METER_COUNT {4};
/// Number of dB scales of the full-band panel: the open panel's and the rail's.
constexpr std::size_t FULL_BAND_SCALE_COUNT {2};

/// The full-band inspector: captioned Mid, Side, and Width sliders laid out as in the band strips,
/// Mid and Side peak meters of the final output on a shared scale,
/// tall vertical bars around the scale while the height fits them and horizontal bars over it otherwise,
/// a full-band correlation meter, and a full-band history lane that its handle or the editor setting hides,
/// when the remaining height fits them.
/// Sliders attach through HistorySliderAttachment, so local edits create undo entries outside host automation.
/// The APVTS, the processor-owned history, and the editor-owned stereo history outlive the panel.
class FullBandPanel final : public juce::Component
{
public:
    FullBandPanel(
        juce::AudioProcessorValueTreeState& parameters,
        plugin_shared::ParameterHistory& history,
        const StereoHistory& stereoHistory
    );

    ~FullBandPanel() override;

    FullBandPanel(const FullBandPanel&) = delete;
    FullBandPanel(FullBandPanel&&) = delete;
    FullBandPanel& operator=(const FullBandPanel&) = delete;
    FullBandPanel& operator=(FullBandPanel&&) = delete;

    [[nodiscard]] std::array<ParameterSlider, FULL_BAND_SLIDER_COUNT> getParameterSliders();
    [[nodiscard]] std::array<std::reference_wrapper<plugin_shared::PeakMeter>, FULL_BAND_METER_COUNT>
        getPeakMeters() noexcept;
    [[nodiscard]] std::array<std::reference_wrapper<plugin_shared::PeakMeterScale>, FULL_BAND_SCALE_COUNT>
        getPeakMeterScales() noexcept;
    [[nodiscard]] plugin_shared::CorrelationMeter& getCorrelationMeter() noexcept;
    [[nodiscard]] plugin_shared::DisplayDisclosure& getHistoryDisclosure() noexcept;
    [[nodiscard]] StereoHistoryLane& getHistoryLane() noexcept;
    [[nodiscard]] bool areMetersVertical() const noexcept;
    [[nodiscard]] bool isExpanded() const noexcept;
    [[nodiscard]] bool isHistoryShown() const;
    void clearCorrelation();
    void clearPeaks();
    void discardPendingEdits();
    void pushPeaks(float mid, float side, double elapsedSeconds);
    void refreshHistory(double spanSeconds);
    void setCorrelation(float value, double elapsedSeconds, double persistenceSeconds);
    void setExpanded(bool expanded);
    void setHistoryEnabled(bool enabled);
    void setHistoryToggleCallback(std::function<void()> callback);
    void setHistoryTraces(HistoryTraces traces);
    void setMeterRange(plugin_shared::MeterRange range);
    void setSmoothedReadout(bool smoothed);
    void setToggleCallback(std::function<void()> callback);

    void lookAndFeelChanged() override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void configureSlider(plugin_shared::ControlSlider& slider, juce::Label& label, const juce::String& text);
    void layOutPanel();
    void layOutRail();
    void layOutVerticalMeters(juce::Rectangle<int> area);
    void updateChevronIcons();

    /// Opens or closes the panel, drawn as a line chevron like the editor's other disclosures.
    juce::DrawableButton chevron {"Full band controls", juce::DrawableButton::ImageFitted};
    /// Panel title.
    juce::Label titleLabel;
    /// Mid slider caption.
    juce::Label midLabel;
    /// Side slider caption.
    juce::Label sideLabel;
    /// Width slider caption.
    juce::Label widthLabel;

    /// Full-band Mid gain.
    plugin_shared::ControlSlider midSlider;
    /// Full-band Side gain.
    plugin_shared::ControlSlider sideSlider;
    /// Full-band Width.
    plugin_shared::ControlSlider widthSlider;

    /// Mid peak of the final output in the open panel.
    plugin_shared::PeakMeter midMeter;
    /// Side peak of the final output in the open panel.
    plugin_shared::PeakMeter sideMeter;
    /// Mid peak in the collapsed rail.
    plugin_shared::PeakMeter railMidMeter;
    /// Side peak in the collapsed rail.
    plugin_shared::PeakMeter railSideMeter;
    /// Scale under the open panel's meters.
    plugin_shared::PeakMeterScale meterScale;
    /// Scale between the rail's meters.
    plugin_shared::PeakMeterScale railScale;
    /// Correlation of the full-band sum after the full-band stage.
    plugin_shared::CorrelationMeter correlationMeter {"Full band"};
    /// Hides the history lane from the row above it, or restores it from a labelled row at the bottom of the panel.
    plugin_shared::DisplayDisclosure historyDisclosure {
        "Full band history",
        true,
        plugin_shared::DisclosureDirection::down
    };
    /// History of the full-band correlation and width.
    StereoHistoryLane historyLane;

    /// Binds the Mid slider to its parameter, destroyed before the slider.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> midAttachment;
    /// Binds the Side slider to its parameter, destroyed before the slider.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> sideAttachment;
    /// Binds the Width slider to its parameter, destroyed before the slider.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> widthAttachment;

    /// Whether the editor setting shows the history lane when it fits.
    bool historyEnabled {true};
    /// Whether the panel is open rather than a rail.
    bool open {false};
    /// Whether the open panel shows its peak meters as tall vertical bars around the scale.
    bool verticalMeters {false};
    /// Called on the message thread when the history handle asks to show or hide the lane.
    std::function<void()> onHistoryToggle;
    /// Called on the message thread when the chevron asks to open or close the panel.
    std::function<void()> onToggle;
};
}  // namespace esgrove::image_control
