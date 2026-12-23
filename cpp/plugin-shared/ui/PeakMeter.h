/// Declares PeakMeter, a read-only peak meter of one signal with release ballistics, a peak hold,
/// and an optional held-peak readout, and PeakMeterScale, the dB scale beside the meters.
/// ImageControl shows them for its full-band output, and MS Control for its output.

#pragma once

#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <limits>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
/// How fast the peak bar falls after a peak, in dB per second.
constexpr double PEAK_BAR_RELEASE_DB_PER_SECOND {24.0};
/// How long the peak-hold marker holds before it starts to fall, in seconds.
constexpr double PEAK_HOLD_SECONDS {1.0};
/// How fast the peak-hold marker falls after the hold, in dB per second.
constexpr double PEAK_HOLD_RELEASE_DB_PER_SECOND {12.0};

/// One number of the peak meter scale and where the scale draws it.
struct ScaleNumber final {
    /// Area the number is centred in, in the coordinates of the scale.
    juce::Rectangle<float> bounds;
    /// Level the number shows, in dBFS.
    float decibels {0.0F};
};

/// One tick of the peak meter scale and where the scale draws it.
struct ScaleTick final {
    /// Area the tick fills, in the coordinates of the scale.
    juce::Rectangle<float> bounds;
    /// Level the tick marks, in dBFS.
    float decibels {0.0F};
};

/// Corner radius of a meter track, in pixels.
/// The track continues this far past each end of the meter range,
/// so its rounded ends lie outside the first and the last scale tick.
constexpr float PEAK_TRACK_RADIUS {corner_radius::CONTROL * 0.5F};
/// Colour of a meter's 0 dBFS line and of the scale ticks that continue it, stronger than the other ticks.
constexpr ColourRole PEAK_ZERO_LINE_ROLE {ColourRole::textSecondary};

[[nodiscard]] ColourRole peakScaleTickRole(float decibels) noexcept;
[[nodiscard]] juce::Font peakScaleFont();
[[nodiscard]] juce::String peakScaleText(float decibels);
[[nodiscard]] std::vector<int> peakScaleLabelPriority(MeterRange range);

/// A read-only peak meter of one signal, horizontal when wider than tall and vertical otherwise,
/// where a meter with a readout has a thicker bar,
/// with a short caption, such as "M", before its bar in its own colour.
/// The bar rises instantly and falls at PEAK_BAR_RELEASE_DB_PER_SECOND, so it follows the music smoothly.
/// A thin marker holds the recent peak for PEAK_HOLD_SECONDS, then falls at PEAK_HOLD_RELEASE_DB_PER_SECOND.
/// The optional readout shows the highest peak since it was last clicked, highlighted above 0 dBFS,
/// beside a horizontal bar and below a vertical one.
/// Ballistics run on the message thread from the elapsed seconds the editor supplies.
class PeakMeter final : public juce::Component, public juce::SettableTooltipClient
{
public:
    PeakMeter(const juce::String& signal, ColourRole barRole, bool showReadout);

    [[nodiscard]] juce::Colour colour() const;
    [[nodiscard]] juce::Rectangle<float> levelBounds() const;
    [[nodiscard]] juce::Rectangle<float> readoutBounds() const;
    [[nodiscard]] juce::Rectangle<float> trackBounds() const;
    [[nodiscard]] MeterRange meterRange() const noexcept;
    [[nodiscard]] juce::String caption() const;
    [[nodiscard]] juce::String readoutText() const;
    [[nodiscard]] juce::String valueText() const;
    [[nodiscard]] std::optional<float> heldPeakDecibels() const;
    [[nodiscard]] float holdDecibels() const noexcept;
    [[nodiscard]] float levelDecibels() const noexcept;
    void clear();
    void push(float peak, double elapsedSeconds);
    void resetHold();
    void setMeterRange(MeterRange newRange);

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void mouseDown(const juce::MouseEvent& event) override;
    void paint(juce::Graphics& graphics) override;

private:
    void notifyChanges(const juce::String& previousReadout, float previousLevel, float previousHold);

    /// Role of the active theme that colours the bar and its caption.
    ColourRole barRole;
    /// Levels at the two ends of the bar.
    MeterRange range;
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

/// The dB scale of the peak meters: a tick every PEAK_SCALE_TICK_DB over its range with numbers where they fit,
/// horizontal under the open panel's meters and vertical between the rail's meters.
/// Its level bounds span exactly the level bounds of the meters, so the ticks line up with the bars,
/// and it keeps room past both ends of them, so the numbers of the first and the last tick centre on their ticks.
/// The ticks of a vertical scale reach its two edges, where the panel places the meter tracks,
/// and the 0 dBFS ticks continue the 0 dBFS lines of the meters in their colour. It is decorative.
class PeakMeterScale final : public juce::Component
{
public:
    PeakMeterScale();

    [[nodiscard]] MeterRange meterRange() const noexcept;
    [[nodiscard]] juce::Rectangle<float> levelBounds() const;
    [[nodiscard]] std::vector<ScaleNumber> numbers() const;
    [[nodiscard]] std::vector<ScaleTick> ticks() const;
    [[nodiscard]] std::vector<float> labelledDecibels() const;
    void setBoundsAroundLevels(juce::Rectangle<int> levels);
    void setMeterRange(MeterRange newRange);

    void paint(juce::Graphics& graphics) override;

private:
    /// Levels at the two ends of the scale.
    MeterRange range;
};
}  // namespace esgrove::plugin_shared
