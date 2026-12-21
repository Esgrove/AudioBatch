/// Declares PeakMeter, a read-only peak meter of one signal with release ballistics, a peak hold,
/// and an optional held-peak readout, and PeakMeterScale, the dB scale beside the meters.
/// ImageControl shows them for its full-band output, and MS Control for its output.

#pragma once

#include "shared/ui/Theme.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <limits>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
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
    PeakMeter(const juce::String& signal, ColourRole barRole, bool showReadout);

    [[nodiscard]] juce::Colour colour() const;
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

    /// Role of the active theme that colours the bar and its caption.
    ColourRole barRole;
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
}  // namespace esgrove::plugin_shared
