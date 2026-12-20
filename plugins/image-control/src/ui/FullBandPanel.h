/// Declares FullBandPanel, the collapsible right-side inspector for the full-band Mid, Side, and Width stage,
/// PeakMeter, the Mid and Side peak meters of the final output that it shows,
/// and PeakMeterScale, the dB scale beside those meters.
/// Collapsed, the panel is a narrow rail with a chevron and two small live peak meters on a shared scale.

#pragma once

#include "Parameters.h"
#include "ui/BandStrip.h"
#include "ui/ControlSlider.h"
#include "ui/HistoryAttachments.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::image_control
{
class ParameterHistory;

/// Width of the open full-band panel, in pixels.
constexpr int FULL_BAND_PANEL_WIDTH {260};
/// Width of the collapsed full-band rail, which fits two captioned meters around a numbered scale, in pixels.
constexpr int FULL_BAND_RAIL_WIDTH {36};
/// Smallest height that fits the panel's title, captioned sliders, and peak meters with their scale, in pixels.
constexpr int FULL_BAND_PANEL_MIN_HEIGHT {230};
/// Lowest level on the peak meter scale, in dBFS.
constexpr float PEAK_METER_MIN_DB {-48.0F};
/// Highest level on the peak meter scale, in dBFS.
constexpr float PEAK_METER_MAX_DB {6.0F};
/// Distance between the ticks of the peak meter scale, in dB.
constexpr float PEAK_SCALE_TICK_DB {6.0F};
/// How fast the peak bar falls after a peak, in dB per second.
constexpr double PEAK_BAR_RELEASE_DB_PER_SECOND {24.0};
/// How long the peak-hold marker holds before it starts to fall, in seconds.
constexpr double PEAK_HOLD_SECONDS {1.0};
/// How fast the peak-hold marker falls after the hold, in dB per second.
constexpr double PEAK_HOLD_RELEASE_DB_PER_SECOND {12.0};
/// Scale values that get a number, in the order they claim space, so the ends and 0 dBFS always show.
constexpr std::array<float, 10>
    PEAK_SCALE_LABEL_PRIORITY {0.0F, -48.0F, 6.0F, -24.0F, -12.0F, -36.0F, -6.0F, -18.0F, -30.0F, -42.0F};

[[nodiscard]] float peakMeterProportion(float decibels);
[[nodiscard]] juce::String peakScaleText(float decibels);

/// A read-only peak meter of one signal, horizontal when wider than tall and vertical otherwise,
/// with a short caption, such as "M", before its bar in its own colour.
/// The bar rises instantly and falls at PEAK_BAR_RELEASE_DB_PER_SECOND, so it follows the music smoothly.
/// A thin marker holds the recent peak for PEAK_HOLD_SECONDS, then falls at PEAK_HOLD_RELEASE_DB_PER_SECOND.
/// The optional readout shows the highest peak since it was last clicked, highlighted above 0 dBFS.
/// Ballistics run on the message thread from the elapsed seconds the editor supplies.
class PeakMeter final : public juce::Component, public juce::SettableTooltipClient
{
public:
    PeakMeter(const juce::String& signal, juce::Colour barColour, bool showReadout);

    [[nodiscard]] juce::Colour colour() const noexcept;
    [[nodiscard]] juce::Rectangle<float> trackBounds() const;
    [[nodiscard]] juce::String caption() const;
    [[nodiscard]] juce::String readoutText() const;
    [[nodiscard]] juce::String valueText() const;
    [[nodiscard]] std::optional<float> heldPeakDecibels() const;
    [[nodiscard]] float holdDecibels() const noexcept;
    [[nodiscard]] float levelDecibels() const noexcept;
    void clear();
    void push(float peak, double elapsedSeconds);
    void resetHold();

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void mouseDown(const juce::MouseEvent& event) override;
    void paint(juce::Graphics& graphics) override;

private:
    void notifyChanges(const juce::String& previousReadout, float previousLevel, float previousHold);

    /// Colour of the bar and its caption.
    juce::Colour barColour;
    /// Short caption before the bar, the first letter of the signal.
    juce::String shortCaption;
    /// Highest peak since the readout was last reset, in dBFS, or empty before any signal.
    std::optional<float> heldPeak;
    /// Hold time left before the marker starts to fall, in seconds.
    double holdRemaining {0.0};
    /// Displayed bar level, in dBFS, negative infinity when silent.
    float level {-std::numeric_limits<float>::infinity()};
    /// Displayed peak-hold marker level, in dBFS, negative infinity when silent.
    float holdLevel {-std::numeric_limits<float>::infinity()};
    /// Whether the meter draws the held-peak readout beside its bar.
    bool readout {true};
};

/// The dB scale of the peak meters: a tick every PEAK_SCALE_TICK_DB with numbers where they fit,
/// horizontal under the open panel's meters and vertical between the rail's meters.
/// Its long axis spans exactly the meter tracks, so the ticks line up with the bars. It is decorative.
class PeakMeterScale final : public juce::Component
{
public:
    PeakMeterScale();

    [[nodiscard]] std::vector<float> labelledDecibels() const;

    void paint(juce::Graphics& graphics) override;
};

/// The full-band inspector: captioned Mid, Side, and Width sliders laid out as in the band strips,
/// Mid and Side peak meters of the final output on a shared scale,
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
    void setHistoryTraces(HistoryTraces traces);
    void setSmoothedReadout(bool smoothed);
    void setToggleCallback(std::function<void()> callback);

    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void configureSlider(ControlSlider& slider, juce::Label& label, const juce::String& text);
    void layOutPanel();
    void layOutRail();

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
    ControlSlider midSlider;
    /// Full-band Side gain.
    ControlSlider sideSlider;
    /// Full-band Width.
    ControlSlider widthSlider;

    /// Mid peak of the final output in the open panel.
    PeakMeter midMeter;
    /// Side peak of the final output in the open panel.
    PeakMeter sideMeter;
    /// Mid peak in the collapsed rail.
    PeakMeter railMidMeter;
    /// Side peak in the collapsed rail.
    PeakMeter railSideMeter;
    /// Scale under the open panel's meters.
    PeakMeterScale meterScale;
    /// Scale between the rail's meters.
    PeakMeterScale railScale;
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
