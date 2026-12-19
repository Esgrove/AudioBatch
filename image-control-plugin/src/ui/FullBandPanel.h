/// Declares FullBandPanel, the collapsible right-side inspector for the full-band Mid, Side, and Width stage,
/// and PeakMeter, the Mid and Side peak meters of the final output that it shows.
/// Collapsed, the panel is a narrow rail with a chevron and two small live peak meters.

#pragma once

#include "ui/BandStrip.h"
#include "ui/ControlSlider.h"
#include "ui/HistoryAttachments.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <limits>
#include <memory>
#include <optional>

namespace esgrove::image_control
{
class ParameterHistory;

/// Width of the open full-band panel, in pixels.
constexpr int FULL_BAND_PANEL_WIDTH {260};
/// Width of the collapsed full-band rail, in pixels.
constexpr int FULL_BAND_RAIL_WIDTH {24};
/// Smallest height that fits the panel's title, sliders, and peak meters, in pixels.
constexpr int FULL_BAND_PANEL_MIN_HEIGHT {166};
/// Lowest level on the peak meter scale, in dBFS.
constexpr float PEAK_METER_MIN_DB {-48.0F};
/// Highest level on the peak meter scale, in dBFS.
constexpr float PEAK_METER_MAX_DB {6.0F};
/// How long a peak holds before it starts to fall, in seconds.
constexpr double PEAK_HOLD_SECONDS {1.0};
/// How fast a held peak falls after the hold, in dB per second.
constexpr double PEAK_RELEASE_DB_PER_SECOND {12.0};

/// A read-only peak meter of one signal, horizontal when wider than tall and vertical otherwise.
/// The bar rises instantly, holds for PEAK_HOLD_SECONDS, then falls at PEAK_RELEASE_DB_PER_SECOND.
/// The optional readout shows the highest peak since it was last clicked, highlighted above 0 dBFS.
/// Ballistics run on the message thread from the elapsed seconds the editor supplies.
class PeakMeter final : public juce::Component, public juce::SettableTooltipClient
{
public:
    PeakMeter(const juce::String& signal, bool showReadout);

    [[nodiscard]] juce::String readoutText() const;
    [[nodiscard]] juce::String valueText() const;
    [[nodiscard]] std::optional<float> heldPeakDecibels() const;
    [[nodiscard]] float levelDecibels() const noexcept;
    void clear();
    void push(float peak, double elapsedSeconds);
    void resetHold();

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void mouseDown(const juce::MouseEvent& event) override;
    void paint(juce::Graphics& graphics) override;

private:
    void notifyChanges(const juce::String& previousValue, float previousLevel);

    /// Highest peak since the readout was last reset, in dBFS, or empty before any signal.
    std::optional<float> heldPeak;
    /// Hold time left before the bar starts to fall, in seconds.
    double holdRemaining {0.0};
    /// Displayed bar level, in dBFS, negative infinity when silent.
    float level {-std::numeric_limits<float>::infinity()};
    /// Whether the meter draws the held-peak readout beside its bar.
    bool readout {true};
};

/// The full-band inspector: Mid and Side sliders with peak meters, a Width slider,
/// a full-band correlation meter, and a full-band history lane when the remaining height fits it.
/// Sliders attach through HistorySliderAttachment, so local edits create undo entries outside host automation.
/// The APVTS, the processor-owned history, and the editor-owned stereo history outlive the panel.
class FullBandPanel final : public juce::Component
{
public:
    FullBandPanel(
        juce::AudioProcessorValueTreeState& parameters,
        ParameterHistory& history,
        const StereoHistory& stereoHistory
    );

    ~FullBandPanel() override;

    FullBandPanel(const FullBandPanel&) = delete;
    FullBandPanel(FullBandPanel&&) = delete;
    FullBandPanel& operator=(const FullBandPanel&) = delete;
    FullBandPanel& operator=(FullBandPanel&&) = delete;

    [[nodiscard]] bool isExpanded() const noexcept;
    [[nodiscard]] bool isHistoryShown() const;
    void clearCorrelation();
    void clearPeaks();
    void discardPendingEdits();
    void pushPeaks(float mid, float side, double elapsedSeconds);
    void refreshHistory(double spanSeconds);
    void setCorrelation(float value, double elapsedSeconds, double persistenceSeconds);
    void setExpanded(bool expanded);
    void setSmoothedReadout(bool smoothed);
    void setToggleCallback(std::function<void()> callback);

    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void configureSlider(ControlSlider& slider, juce::Label& label, const juce::String& text);

    /// Opens or closes the panel.
    juce::ShapeButton chevron {"Full band controls", {}, {}, {}};
    /// Panel title.
    juce::Label titleLabel;
    /// Mid slider caption.
    juce::Label midLabel;
    /// Side slider caption.
    juce::Label sideLabel;
    /// Width slider caption.
    juce::Label widthLabel;

    /// Full-band Mid gain.
    ControlSlider midSlider;
    /// Full-band Side gain.
    ControlSlider sideSlider;
    /// Full-band Width.
    ControlSlider widthSlider;

    /// Mid peak of the final output in the open panel.
    PeakMeter midMeter {"Mid", true};
    /// Side peak of the final output in the open panel.
    PeakMeter sideMeter {"Side", true};
    /// Mid peak in the collapsed rail.
    PeakMeter railMidMeter {"Mid", false};
    /// Side peak in the collapsed rail.
    PeakMeter railSideMeter {"Side", false};
    /// Correlation of the full-band sum after the full-band stage.
    BandCorrelationMeter correlationMeter {"Full band"};
    /// History of the full-band correlation and width.
    StereoHistoryLane historyLane;

    /// Binds the Mid slider to its parameter, destroyed before the slider.
    std::unique_ptr<HistorySliderAttachment> midAttachment;
    /// Binds the Side slider to its parameter, destroyed before the slider.
    std::unique_ptr<HistorySliderAttachment> sideAttachment;
    /// Binds the Width slider to its parameter, destroyed before the slider.
    std::unique_ptr<HistorySliderAttachment> widthAttachment;

    /// Whether the panel is open rather than a rail.
    bool open {false};
    /// Called on the message thread when the chevron asks to open or close the panel.
    std::function<void()> onToggle;
};
}  // namespace esgrove::image_control
