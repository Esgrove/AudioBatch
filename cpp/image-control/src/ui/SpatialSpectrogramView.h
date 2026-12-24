/// Declares SpatialSpectrogramView, the horizontal spatial spectrogram of the ImageControl editor.
/// Frequency runs left to right on a logarithmic axis
/// and stereo position from full left at the top to full right at the bottom.
/// The ParticleRenderer draws the particles on the GPU,
/// and the view paints the grid, the bands, and the crossovers over them.
/// The crossovers are vertical lines that can be dragged, a band can be dragged sideways to move it,
/// and Left/Right moves the hovered boundary or band in frequency-relative steps, with Shift for fine adjustment,
/// a vertical drag or the mouse wheel over a band with Ctrl or Cmd changes its mid gain,
/// and with Alt or Option, or the plain mouse wheel, its side gain.
/// Bands that the solos mute are veiled.
/// An optional curve over the left end draws the position profile, the energy at each stereo position.

#pragma once

#include "dsp/BandResponse.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "ui/PositionProfile.h"
#include "ui/SpectrogramParticles.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <limits>
#include <optional>
#include <span>

namespace esgrove::plugin_shared
{
class ParameterHistory;
}  // namespace esgrove::plugin_shared

namespace esgrove::image_control
{
namespace test
{
struct SpectrogramViewTestAccess;
}

/// Cached response geometry and colours, independent of hover opacity and the band's processing controls.
struct SpectrogramBandResponses {
    /// Plot bounds the response paths were built for.
    juce::Rectangle<float> plot;
    /// Closed shapes under each band's response curve.
    std::array<juce::Path, BAND_COUNT> fills;
    /// Filled outlines of the response strokes, including their fixed thickness.
    std::array<juce::Path, BAND_COUNT> strokes;
    /// Frequency-derived band colours shared by the regions and response paths.
    std::array<juce::Colour, BAND_COUNT> colours;
    /// Ordered crossover frequencies used to derive the four responses.
    Crossovers crossovers {};
    /// Frequency projection used to sample the response curves.
    FrequencyScale scale {FrequencyScale::logarithmic};
};

/// Corner radius of the plot inside the spectrogram box, in logical pixels.
/// The view cuts it out of the box and the renderer rounds the picture to it.
constexpr float SPECTROGRAM_PLOT_CORNER_RADIUS {plugin_shared::corner_radius::PLOT};

/// What a mouse drag on the spectrogram changes, chosen when the button goes down.
/// A drag on a crossover line moves that crossover, a drag on a band moves the band,
/// and a vertical drag on a band changes its mid gain with Ctrl or Cmd held, and its side gain with Alt or Option.
enum class SpectrogramDrag : std::uint8_t {
    none,
    crossover,
    band,
    midGain,
    sideGain,
};

/// What of the spectrogram is at a point. A crossover wins over a band, as it does for a drag,
/// so at most one of them is set, and neither outside the plot.
struct SpectrogramTarget {
    /// Crossover line at the point, if any.
    std::optional<std::size_t> crossover;
    /// Band at the point, if any.
    std::optional<std::size_t> band;
};

/// A parameter the view edits, and its id for the local history.
struct SpectrogramParameter {
    /// The parameter, owned by the parameter tree, which outlives the view.
    std::reference_wrapper<juce::RangedAudioParameter> parameter;
    /// Id of the parameter.
    juce::String id;
};

/// What the overlays show, compared on every display refresh, so the view repaints only when it changes.
struct SpectrogramOverlayState {
    [[nodiscard]] bool operator==(const SpectrogramOverlayState& other) const;

    plugin_shared::StereoPositionCurve positionCurve;
    std::array<float, BAND_COUNT> bandHighlights {};
    std::array<float, CROSSOVER_COUNT> crossoverHighlights {};
    Crossovers crossovers {};
    std::array<double, BAND_COUNT> bandWidths {};
    std::array<bool, BAND_COUNT> mutedBands {};
    float positionCurveOpacity {0.0F};
    bool renderingBypassed {false};
    bool renderingUnavailable {false};
    bool pictureShown {false};
};

/// The spatial spectrogram's box, axes, band regions, and crossover lines.
/// The editor advances it once per display refresh, which animates the hover highlights.
/// The plot inside the box is transparent, so the particles the GPU draws behind the editor show through.
/// Without a usable renderer the view paints the background of the plot itself.
class SpatialSpectrogramView final : public juce::Component, public juce::TooltipClient
{
public:
    SpatialSpectrogramView(
        juce::AudioProcessorValueTreeState& parameters,
        juce::ValueTree editorState,
        plugin_shared::ParameterHistory& history
    );

    ~SpatialSpectrogramView() override;

    SpatialSpectrogramView(const SpatialSpectrogramView&) = delete;
    SpatialSpectrogramView(SpatialSpectrogramView&&) = delete;
    SpatialSpectrogramView& operator=(const SpatialSpectrogramView&) = delete;
    SpatialSpectrogramView& operator=(SpatialSpectrogramView&&) = delete;

    [[nodiscard]] juce::Path positionProfileLine() const;
    [[nodiscard]] juce::Path positionProfilePath() const;
    [[nodiscard]] juce::Rectangle<float> crossoverLabelBounds(std::size_t crossover) const;
    [[nodiscard]] juce::Rectangle<float> getPlotBounds() const;
    [[nodiscard]] bool isPictureShown() const noexcept;
    [[nodiscard]] juce::Rectangle<float> getPositionProfileBounds() const;
    [[nodiscard]] std::optional<std::size_t> getHoveredBand() const;
    [[nodiscard]] float positionCurveOpacity() const;
    [[nodiscard]] SpectrogramTarget targetAt(juce::Point<float> position) const;

    void advance(double seconds);
    void endDrag();
    void resetBand(std::size_t band);
    void resetCrossover(std::size_t crossover);
    void setBandResponseSettings(const BandResponseSettings& settings);
    void setFrameStatistics(std::optional<double> rate, std::optional<double> gpuMilliseconds);
    void setFrequencyScale(FrequencyScale newScale);
    void setMaximized(bool maximized);
    void setPositionCurve(const plugin_shared::StereoPositionCurve& curve);
    void setPositionProfile(const PositionProfile& profile);
    void setPositionProfileRange(double decibels);
    void setPositionProfileShown(bool shown);
    void setRenderingBypassed(bool bypassed);
    void setPictureShown(bool shown);
    void setRenderingUnavailable(bool unavailable);

    bool keyPressed(const juce::KeyPress& key) override;
    void mouseDoubleClick(const juce::MouseEvent& event) override;
    void mouseDown(const juce::MouseEvent& event) override;
    void mouseDrag(const juce::MouseEvent& event) override;
    void mouseExit(const juce::MouseEvent& event) override;
    void mouseMove(const juce::MouseEvent& event) override;
    void mouseUp(const juce::MouseEvent& event) override;
    void mouseWheelMove(const juce::MouseEvent& event, const juce::MouseWheelDetails& wheel) override;
    void modifierKeysChanged(const juce::ModifierKeys& modifiers) override;
    void paint(juce::Graphics& graphics) override;

    [[nodiscard]] juce::String getTooltip() override;

private:
    friend struct test::SpectrogramViewTestAccess;

    [[nodiscard]] const SpectrogramBandResponses& bandResponses(const Crossovers& crossovers);
    [[nodiscard]] Crossovers currentCrossovers() const;
    [[nodiscard]] SpectrogramOverlayState currentOverlayState() const;
    [[nodiscard]] juce::Rectangle<float> bandNameArea(std::size_t band, const Crossovers& crossovers) const;
    [[nodiscard]] juce::Rectangle<float> bandWidthLabelBounds(std::size_t band, const Crossovers& crossovers) const;
    [[nodiscard]] juce::Rectangle<float> framesPerSecondArea() const;
    [[nodiscard]] juce::String framesPerSecondText() const;
    [[nodiscard]] juce::Rectangle<float> frequencyAxisLabelBounds(double frequency) const;
    [[nodiscard]] juce::Rectangle<float> positionAxisLabelBounds(double position) const;
    [[nodiscard]] juce::Rectangle<float> positionCurveLabelBounds(float difference, bool leftChannel) const;
    [[nodiscard]] juce::Point<float> positionCurvePoint(float difference, bool leftChannel) const;
    [[nodiscard]] juce::Point<float> positionProfilePoint(std::size_t bin) const;
    [[nodiscard]] std::array<bool, BAND_COUNT> mutedBands() const;
    [[nodiscard]] std::span<const double> gridFrequencies() const;
    [[nodiscard]] std::span<const double> gridLineFrequencies() const;

    [[nodiscard]] std::optional<std::size_t> bandAt(float x) const;
    [[nodiscard]] std::optional<std::size_t> crossoverNear(float x) const;

    [[nodiscard]] bool isLinked(std::size_t band) const;
    [[nodiscard]] double bandWidth(std::size_t band) const;
    [[nodiscard]] double xToFrequency(float x) const;
    [[nodiscard]] float frequencyToX(double frequency) const;
    [[nodiscard]] float positionToY(double position) const;

    void beginHistoryEdit(const juce::String& name);
    void endHistoryEdit();
    void setLocalValue(juce::RangedAudioParameter& parameter, const juce::String& parameterId, float value);

    void applyGainChange(std::size_t band, bool mid, float change);
    void applyKeyboardCrossovers(const Crossovers& before, const Crossovers& after, const juce::String& name);
    void changeBandGain(const juce::MouseEvent& event);
    void moveBand(const juce::MouseEvent& event);
    void moveCrossover(const juce::MouseEvent& event);
    void addPositionProfileCurve(juce::Path& path, std::size_t bin) const;
    void paintAxisLabels(juce::Graphics& graphics) const;
    void paintBandResponses(juce::Graphics& graphics, const Crossovers& crossovers);
    void paintBands(juce::Graphics& graphics, const Crossovers& crossovers);
    void paintCrossovers(juce::Graphics& graphics, const Crossovers& crossovers) const;
    void paintFramesPerSecond(juce::Graphics& graphics) const;
    void paintGrid(juce::Graphics& graphics) const;
    void paintPositionCurve(juce::Graphics& graphics) const;
    void paintPositionProfile(juce::Graphics& graphics) const;
    void paintPositionProfileTicks(juce::Graphics& graphics) const;
    void paintRenderingStatus(juce::Graphics& graphics) const;
    void updateCursor(const juce::ModifierKeys& modifiers);
    void updateHover(juce::Point<float> position);

    /// Evaluates the realized band magnitudes the response overlay draws.
    BandResponseModel responseModel;
    /// Geometry cached by plot bounds, scale, and ordered crossovers, excluding animated opacity.
    std::optional<SpectrogramBandResponses> cachedBandResponses;
    /// Number of cache rebuilds, observable by CPU-only regression tests through the test access friend.
    std::uint64_t bandResponseBuilds {0};
    /// What the overlays showed when the view last repainted.
    SpectrogramOverlayState shownOverlay;
    /// The stereo position curve the particles are placed with, which the curve overlay draws.
    plugin_shared::StereoPositionCurve positionCurve;
    /// The newest position profile, which another range draws again.
    PositionProfile positionProfile {};
    /// How far the position profile reaches across its strip at each position bin, from 0 to 1.
    PositionProfile positionProfileReach {};
    /// Slope of the profile's curve at each position bin, in reach per bin.
    PositionProfile positionProfileSlopes {};
    /// The editor settings, which hold the Link toggle of each band.
    juce::ValueTree editorSettings;

    /// Processor-owned local history, which outlives this view.
    plugin_shared::ParameterHistory& history;
    /// Generation of the host state when the explicit local gesture started.
    std::uint64_t historyGeneration {0};
    /// Whether this view owns a local history frame, independent of its parameter host gestures.
    bool historyEditing {false};

    /// Crossover parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, CROSSOVER_COUNT> crossoverParameters;
    /// Mid gain parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> midParameters;
    /// Pan parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> panParameters;
    /// Recover parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> recoverParameters;
    /// Side gain parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> sideParameters;
    /// Solo parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> soloParameters;
    /// Independent Width parameters, owned by the parameter tree, which outlives this view.
    std::array<std::reference_wrapper<juce::RangedAudioParameter>, BAND_COUNT> widthParameters;
    /// Animated hover highlight of each band, from 0 to 1.
    std::array<float, BAND_COUNT> bandHighlights {};
    /// Animated hover highlight of each crossover, from 0 to 1.
    std::array<float, CROSSOVER_COUNT> crossoverHighlights {};

    /// Crossovers when the current drag started.
    Crossovers dragStartCrossovers {};

    /// Band being moved or having its gains changed, if any.
    std::optional<std::size_t> draggedBand;
    /// Crossover being dragged, if any.
    std::optional<std::size_t> draggedCrossover;
    /// Band under the pointer, if any.
    std::optional<std::size_t> hoveredBand;
    /// Crossover under the pointer, if any.
    std::optional<std::size_t> hoveredCrossover;
    /// Display refresh rate shown in the top-right corner, or empty when the readout is off.
    std::optional<double> framesPerSecond;
    /// GPU time of one frame shown next to the refresh rate, in milliseconds, or empty when it is not measured.
    std::optional<double> gpuFrameMilliseconds;

    /// Level range of the position profile, in dB below its peak.
    double positionProfileRange {DEFAULT_POSITION_PROFILE_RANGE_DB};
    /// Seconds since the position curve last changed, which time the curve overlay.
    /// Infinite until the curve changes after it was first set, so opening the editor does not show the overlay.
    double positionCurveAge {std::numeric_limits<double>::infinity()};
    /// Whether the position curve was set at least once.
    bool positionCurveSet {false};

    /// What the current drag changes.
    SpectrogramDrag drag {SpectrogramDrag::none};
    /// How frequency maps onto the horizontal axis.
    FrequencyScale scale {FrequencyScale::logarithmic};
    /// Mid gain in dB of the dragged band when its gain drag started.
    float dragStartMid {0.0F};
    /// Side gain in dB of the dragged band when its gain drag started.
    float dragStartSide {0.0F};
    /// Smooth mouse wheel movement not yet turned into a whole step.
    float wheelRemainder {0.0F};
    /// Whether the current mid gain drag moves Side with Mid, as the band's Link asks.
    bool dragLinked {false};
    /// Whether the particles are not drawn, while the audio keeps being processed.
    bool renderingBypassed {false};
    /// Whether the GPU renderer could not start or could not draw the plot size.
    bool renderingUnavailable {false};
    /// Whether the GPU picture is behind the window, so the plot is transparent.
    bool pictureShown {false};
    /// Expands the plot to a thin panel inset and draws both axes as noninteractive overlays inside it.
    bool maximized {false};
    /// Whether the position profile lies over the left end of the plot.
    bool positionProfileShown {false};
};
}  // namespace esgrove::image_control
