/// Implements SpatialSpectrogramView: the box around the GPU-drawn plot,
/// the grid and band overlays with their hover animation, and the position profile strip.
/// The mouse and its gestures are in SpatialSpectrogramViewInput.cpp.

#include "ui/SpatialSpectrogramView.h"

#include "dsp/BandResponse.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "plugin-shared/ui/PlotReadout.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"
#include "ui/PositionProfile.h"
#include "ui/SpectrogramParticles.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <functional>
#include <optional>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Smallest highlight change that still counts as animating. Closer to the target, the highlight snaps to it.
constexpr float HIGHLIGHT_SNAP {0.002F};

/// Time constant of the hover animations, in seconds.
constexpr double HIGHLIGHT_SECONDS {0.08};
/// Opacity of the dark veil over a band that the solos of other bands mute.
constexpr float MUTED_BAND_ALPHA {0.55F};

/// Equal horizontal plot insets leave compact room for position labels on the left.
constexpr float PLOT_SIDE_INSET {16.0F};
/// Thin border retained by the maximized plot inside the editor's unchanged section bounds.
constexpr float MAXIMIZED_PLOT_INSET {2.0F};
/// Inside-position pills leave their glyphs clear of the rounded plot edge.
constexpr float POSITION_AXIS_LABEL_WIDTH {20.0F};
/// Width of the position profile on the mel axis, in pixels.
constexpr float MEL_POSITION_PROFILE_WIDTH {56.0F};
/// Highest frequency that the position profile covers on the logarithmic axis, in Hz.
/// The profile starts at the left end of the axis, and overlaps the lowest analyzed content a little.
constexpr double POSITION_PROFILE_MAX_FREQUENCY {24.0};
/// Opacity of the fill under the position profile's curve.
constexpr float POSITION_PROFILE_FILL_ALPHA {0.3F};
/// Opacity of the position profile's curve.
constexpr float POSITION_PROFILE_LINE_ALPHA {0.8F};
/// Thickness of the position profile's curve, in pixels.
constexpr float POSITION_PROFILE_LINE_THICKNESS {1.0F};
/// Opacity of the level lines of the position profile.
constexpr float POSITION_PROFILE_TICK_ALPHA {0.35F};
/// Font height of the levels of the position profile.
constexpr float POSITION_PROFILE_TICK_FONT_HEIGHT {10.0F};
/// Height of the frequency labels at the bottom, in pixels.
constexpr float FREQUENCY_GUTTER {18.0F};
/// Horizontal distance within which a click grabs a crossover line, in pixels.
constexpr float GRAB_DISTANCE {6.0F};
/// Font height of the axis and band labels.
constexpr float LABEL_FONT_HEIGHT {11.0F};
/// Space between a line and its label, in pixels.
constexpr float LABEL_INSET {4.0F};
/// Width of a frequency axis label, in pixels.
constexpr float FREQUENCY_LABEL_WIDTH {40.0F};
/// Logarithmic ticks retain bass detail and familiar high-frequency reference points.
constexpr std::array<double, 12> LOG_GRID_FREQUENCIES {
    20,
    30,
    50,
    100,
    200,
    500,
    1000,
    2000,
    5000,
    10'000,
    16'000,
    20'000,
};
/// Mel ticks reduce crowded bass subdivisions and use the extra room above 1 kHz for finer reference lines.
constexpr std::array<double, 16> MEL_GRID_FREQUENCIES {
    20,
    100,
    200,
    500,
    1000,
    2000,
    3000,
    4000,
    6000,
    8000,
    10'000,
    12'000,
    14'000,
    16'000,
    18'000,
    20'000,
};
/// Stereo positions with a grid line, from full left to full right.
constexpr std::array<double, 5> GRID_POSITIONS {1.0, 0.5, 0.0, -0.5, -1.0};
/// Labels of the grid positions.
constexpr std::array<const char*, 5> GRID_POSITION_LABELS {"L", "", "C", "", "R"};
/// Index of the centre line in GRID_POSITIONS.
constexpr std::size_t CENTRE_POSITION_INDEX {2};

/// Opacity of the grid lines.
constexpr float GRID_ALPHA {0.1F};
/// Opacity of the centre line.
constexpr float CENTRE_LINE_ALPHA {0.22F};
/// Opacity of the axis labels.
constexpr float AXIS_LABEL_ALPHA {0.55F};
/// Opacity of the band names.
constexpr float BAND_LABEL_ALPHA {0.7F};
/// Opacity at the top of the colour gradient over a hovered band.
constexpr float BAND_HOVER_ALPHA {0.14F};
/// Opacity of a crossover line at rest.
constexpr float CROSSOVER_ALPHA {0.4F};
/// Thickness of a crossover line at rest, in pixels.
constexpr float CROSSOVER_THICKNESS {1.0F};
/// Thickness of a fully hovered crossover line, in pixels.
constexpr float CROSSOVER_ACTIVE_THICKNESS {2.2F};
/// Thickness of the widest glow layer around a fully hovered crossover line, in pixels.
constexpr float CROSSOVER_GLOW_THICKNESS {16.0F};
/// Opacity of the innermost glow layer around a fully hovered crossover line.
constexpr float CROSSOVER_GLOW_ALPHA {0.3F};
/// Number of glow layers around a hovered crossover line.
constexpr int CROSSOVER_GLOW_LAYERS {4};
/// Opacity of a crossover frequency label at rest.
constexpr float CROSSOVER_LABEL_ALPHA {0.55F};
/// Height of a full band response curve, as a share of the plot height.
constexpr float RESPONSE_HEIGHT_SHARE {0.8F};
/// Horizontal distance between the points of a band response curve, in pixels.
constexpr float RESPONSE_STEP_PIXELS {2.0F};
/// Opacity at the top of the fill under the hovered band's response curve.
constexpr float RESPONSE_FILL_ALPHA {0.18F};
/// Opacity of the hovered band's response curve.
constexpr float RESPONSE_LINE_ALPHA {0.85F};
/// Opacity of the other bands' response curves while a band is hovered.
constexpr float NEIGHBOUR_RESPONSE_ALPHA {0.22F};
/// Thickness of a band response curve, in pixels.
constexpr float RESPONSE_LINE_THICKNESS {1.5F};
/// Space around the text of a label pill, in pixels.
constexpr float PILL_PADDING {4.0F};
/// Opacity of the background of a label pill.
constexpr float PILL_BACKGROUND_ALPHA {0.7F};

/// Width of the frame rate readout, in pixels.
constexpr float FPS_LABEL_WIDTH {150.0F};
/// Opacity of the rendering status text in the middle of the plot.
constexpr float STATUS_ALPHA {0.45F};
/// Font height of the rendering status text.
constexpr float STATUS_FONT_HEIGHT {14.0F};
/// Seconds the position curve overlay stays fully visible after the curve changes.
constexpr double CURVE_HOLD_SECONDS {2.5};
/// Seconds the position curve overlay takes to fade out after it was shown.
constexpr double CURVE_FADE_SECONDS {0.5};
/// Level differences with a guide line in the position curve overlay, in dB.
constexpr std::array<float, 7> CURVE_GUIDE_DIFFERENCES {3.0F, 6.0F, 12.0F, 18.0F, 24.0F, 36.0F, 48.0F};
/// Level difference at the left edge of the drawn curve, as a multiple of the pan edge setting.
constexpr float CURVE_RANGE_PER_EDGE {1.5F};
/// Distance between the dB ticks along the centre line of the drawn curve, in dB.
constexpr float CURVE_TICK_DECIBELS {6.0F};
/// Most dB ticks along the centre line. Wider curves tick at multiples of CURVE_TICK_DECIBELS.
constexpr int CURVE_MAX_TICKS {10};
/// Opacity of the guide lines of the position curve overlay.
constexpr float CURVE_GUIDE_ALPHA {0.3F};
/// Opacity of the guide lines at the pan midpoint and edge.
constexpr float CURVE_SETTING_ALPHA {0.8F};
/// Opacity of the drawn curve.
constexpr float CURVE_LINE_ALPHA {0.9F};
/// Thickness of the drawn curve, in pixels.
constexpr float CURVE_LINE_THICKNESS {2.0F};
/// Horizontal distance between the points of the drawn curve, in pixels.
constexpr float CURVE_STEP_PIXELS {2.0F};

/// Space around the plot inside the box, in pixels.
constexpr float BOX_PADDING {6.0F};

/// Binds indexed parameters required by the fixed layout for the lifetime of the owning parameter tree.
template<std::size_t... Indices>
std::array<std::reference_wrapper<juce::RangedAudioParameter>, sizeof...(Indices)> getViewParameters(
    const juce::AudioProcessorValueTreeState& parameters,
    juce::String (&parameterId)(std::size_t),
    std::index_sequence<Indices...> /*indices*/
)
{
    const auto requiredParameter = [&parameters](const juce::String& identifier) -> juce::RangedAudioParameter& {
        // JUCE owns this nullable lookup result. The fixed layout guarantees it exists and outlives the view.
        auto* parameter = parameters.getParameter(identifier);
        jassert(parameter != nullptr);
        return *parameter;
    };
    return {requiredParameter(parameterId(Indices))...};
}

/// Returns the colour of a band: the frequency colour at its centre on the logarithmic axis.
juce::Colour bandColour(const std::size_t band, const Crossovers& crossovers)
{
    const double low = band == 0 ? static_cast<double>(MIN_FREQUENCY) : static_cast<double>(crossovers.at(band - 1));
    const double high
        = band == CROSSOVER_COUNT ? static_cast<double>(MAX_FREQUENCY) : static_cast<double>(crossovers.at(band));
    const double share = frequencyColourShare(std::sqrt(low * high));
    const LinearColour colour = toSrgb(frequencyColour(static_cast<float>(share)));
    return juce::Colour::fromFloatRGBA(colour.red, colour.green, colour.blue, 1.0F);
}

/// Returns the text of the pill with the Width of a band.
juce::String widthLabel(const double width)
{
    return "Width " + juce::String(width, 2);
}

/// Returns the rounded pill of a short text centred on a point.
juce::Rectangle<float> labelPillBounds(const juce::String& text, const juce::Point<float> centre)
{
    const float width = juce::GlyphArrangement::getStringWidth(plugin_shared::textFont(LABEL_FONT_HEIGHT), text)
        + PILL_PADDING * 2.0F;
    return juce::Rectangle<float>(width, LABEL_FONT_HEIGHT + PILL_PADDING).withCentre(centre);
}

/// Paints a short text in a rounded pill centred on a point, faded by an opacity.
void paintLabelPill(
    juce::Graphics& graphics,
    const juce::String& text,
    const juce::Point<float> centre,
    const float opacity,
    const juce::Colour textColour = juce::Colour(plugin_shared::PLOT_PALETTE.text)
)
{
    const auto pill = labelPillBounds(text, centre);
    graphics.setColour(juce::Colour(plugin_shared::PLOT_PALETTE.window).withAlpha(PILL_BACKGROUND_ALPHA * opacity));
    graphics.fillRoundedRectangle(pill, pill.getHeight() * 0.5F);
    graphics.setColour(textColour.withAlpha(opacity));
    graphics.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
    graphics.drawText(text, pill, juce::Justification::centred);
}

/// Formats a grid frequency, such as 50 or 2k.
juce::String formatGridFrequency(const double frequency)
{
    const auto kilohertz = static_cast<double>(HERTZ_PER_KILOHERTZ);
    if (frequency >= kilohertz) {
        return juce::String(juce::roundToInt(frequency / kilohertz)) + "k";
    }
    return juce::String(juce::roundToInt(frequency));
}

/// Moves an animated value towards its target with a time constant, and snaps it to the target when close,
/// so a settled highlight stops asking for repaints.
float approach(const float value, const float target, const double seconds)
{
    const auto share = static_cast<float>(1.0 - std::exp(-seconds / HIGHLIGHT_SECONDS));
    const float next = value + (target - value) * share;
    return std::abs(target - next) < HIGHLIGHT_SNAP ? target : next;
}

}  // namespace

/// Compares the visible overlay values within floating-point rounding precision to avoid redundant repaints.
bool SpectrogramOverlayState::operator==(const SpectrogramOverlayState& other) const
{
    const auto approximatelyEqual
        = [](const auto first, const auto second) { return juce::approximatelyEqual(first, second); };
    return positionCurve == other.positionCurve
        && std::ranges::equal(bandHighlights, other.bandHighlights, approximatelyEqual)
        && std::ranges::equal(crossoverHighlights, other.crossoverHighlights, approximatelyEqual)
        && std::ranges::equal(crossovers, other.crossovers, approximatelyEqual)
        && std::ranges::equal(bandWidths, other.bandWidths, approximatelyEqual) && mutedBands == other.mutedBands
        && juce::approximatelyEqual(positionCurveOpacity, other.positionCurveOpacity)
        && renderingBypassed == other.renderingBypassed && renderingUnavailable == other.renderingUnavailable
        && pictureShown == other.pictureShown;
}

/// Creates the view, looking up the parameters it reads and changes,
/// and keeping the editor settings for the Link toggles that its mid gain gestures follow.
SpatialSpectrogramView::SpatialSpectrogramView(
    juce::AudioProcessorValueTreeState& parameters,
    juce::ValueTree editorState,
    plugin_shared::ParameterHistory& localHistory
) :
    editorSettings(std::move(editorState)),
    history(localHistory),
    crossoverParameters(
        getViewParameters(parameters, crossoverParameterId, std::make_index_sequence<CROSSOVER_COUNT> {})
    ),
    midParameters(getViewParameters(parameters, midGainParameterId, std::make_index_sequence<BAND_COUNT> {})),
    panParameters(getViewParameters(parameters, panParameterId, std::make_index_sequence<BAND_COUNT> {})),
    recoverParameters(getViewParameters(parameters, recoverParameterId, std::make_index_sequence<BAND_COUNT> {})),
    sideParameters(getViewParameters(parameters, sideGainParameterId, std::make_index_sequence<BAND_COUNT> {})),
    soloParameters(getViewParameters(parameters, soloParameterId, std::make_index_sequence<BAND_COUNT> {})),
    widthParameters(getViewParameters(parameters, widthParameterId, std::make_index_sequence<BAND_COUNT> {}))
{
    // The rounded corners show the editor background and the plot shows the GPU picture,
    // so the view does not fill its whole bounds.
    setOpaque(false);
    responseModel.configure({});
    shownOverlay = currentOverlayState();
}

/// Ends any outstanding host gestures while the processor's parameters still exist.
SpatialSpectrogramView::~SpatialSpectrogramView()
{
    endDrag();
}

/// Returns the shared renderer and interaction area, with gutters for the axis labels only in the standard layout.
juce::Rectangle<float> SpatialSpectrogramView::getPlotBounds() const
{
    if (maximized) {
        return getLocalBounds().toFloat().reduced(MAXIMIZED_PLOT_INSET);
    }
    // Endpoint frequency labels are clamped to the view rather than requiring asymmetric plot gutters.
    return getLocalBounds()
        .toFloat()
        .reduced(PLOT_SIDE_INSET, BOX_PADDING)
        .withTrimmedBottom(FREQUENCY_GUTTER - BOX_PADDING)
        .withTrimmedTop(LABEL_FONT_HEIGHT * 0.5F);
}

/// Returns the area of the position profile over the left end of the plot, or nothing while the profile is off.
/// On the logarithmic axis it covers the lowest frequencies, up to POSITION_PROFILE_MAX_FREQUENCY.
/// The mel axis has hardly any room there, so it covers a fixed width.
juce::Rectangle<float> SpatialSpectrogramView::getPositionProfileBounds() const
{
    if (!positionProfileShown) {
        return {};
    }
    auto plot = getPlotBounds();
    switch (scale) {
        case FrequencyScale::logarithmic:
            return plot.removeFromLeft(frequencyToX(POSITION_PROFILE_MAX_FREQUENCY) - plot.getX());
        case FrequencyScale::mel:
            return plot.removeFromLeft(MEL_POSITION_PROFILE_WIDTH);
    }
    return {};
}

/// Returns the point of the position profile's curve at a bin.
juce::Point<float> SpatialSpectrogramView::positionProfilePoint(const std::size_t bin) const
{
    const auto area = getPositionProfileBounds();
    return {area.getX() + positionProfileReach.at(bin) * area.getWidth(), positionToY(positionProfileBinPosition(bin))};
}

/// Continues a path along the position profile's curve from a bin, where the path must end, to the next one.
void SpatialSpectrogramView::addPositionProfileCurve(juce::Path& path, const std::size_t bin) const
{
    constexpr float third {1.0F / 3.0F};
    const float width = getPositionProfileBounds().getWidth();
    const auto start = positionProfilePoint(bin);
    const auto end = positionProfilePoint(bin + 1);
    const float control = (end.y - start.y) * third;
    path.cubicTo(
        {start.x + positionProfileSlopes.at(bin) * width * third, start.y + control},
        {end.x - positionProfileSlopes.at(bin + 1) * width * third, end.y - control},
        end
    );
}

/// Returns the line of the position profile's curve where it holds energy.
/// Elsewhere the curve lies on the left edge of the plot, which a line would trace.
juce::Path SpatialSpectrogramView::positionProfileLine() const
{
    juce::Path path;
    if (getPositionProfileBounds().isEmpty()) {
        return path;
    }
    bool drawing = false;
    for (std::size_t bin = 0; bin + 1 < POSITION_PROFILE_BINS; ++bin) {
        if (positionProfileReach.at(bin) <= 0.0F && positionProfileReach.at(bin + 1) <= 0.0F) {
            drawing = false;
            continue;
        }
        if (!drawing) {
            path.startNewSubPath(positionProfilePoint(bin));
            drawing = true;
        }
        addPositionProfileCurve(path, bin);
    }
    return path;
}

/// Returns the outline of the position profile's filled curve, which starts from the left edge of the plot
/// and reaches further where more energy sits, with full left at the top.
/// Empty while the profile is off or holds nothing.
juce::Path SpatialSpectrogramView::positionProfilePath() const
{
    juce::Path path;
    const auto area = getPositionProfileBounds();
    if (area.isEmpty() || std::ranges::max(positionProfileReach) <= 0.0F) {
        return path;
    }
    path.startNewSubPath(area.getX(), positionToY(1.0));
    path.lineTo(positionProfilePoint(0));
    for (std::size_t bin = 0; bin + 1 < POSITION_PROFILE_BINS; ++bin) {
        addPositionProfileCurve(path, bin);
    }
    path.lineTo(area.getX(), positionToY(-1.0));
    path.closeSubPath();
    return path;
}

/// Returns the band under the pointer, or the band being dragged, if any.
std::optional<std::size_t> SpatialSpectrogramView::getHoveredBand() const
{
    return hoveredBand;
}

/// Advances the hover highlights by the time since the last display refresh,
/// and repaints the overlays when what they show changed.
void SpatialSpectrogramView::advance(const double seconds)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const float target = hoveredBand == band ? 1.0F : 0.0F;
        bandHighlights.at(band) = approach(bandHighlights.at(band), target, seconds);
    }
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        const bool movedWithBand = drag == SpectrogramDrag::band && draggedBand.has_value()
            && (*draggedBand == crossover || *draggedBand == crossover + 1);
        const bool active = hoveredCrossover == crossover || draggedCrossover == crossover || movedWithBand;
        crossoverHighlights.at(crossover) = approach(crossoverHighlights.at(crossover), active ? 1.0F : 0.0F, seconds);
    }
    positionCurveAge += seconds;

    const SpectrogramOverlayState overlay = currentOverlayState();
    if (overlay != shownOverlay) {
        shownOverlay = overlay;
        repaint();
    }
}

/// Sets the frequency scale of the axis, the grid, and the crossover lines.
void SpatialSpectrogramView::setFrequencyScale(const FrequencyScale newScale)
{
    if (scale != newScale) {
        scale = newScale;
        repaint();
    }
}

/// Sets what the band response overlay depends on besides the crossovers:
/// the sample rate, the phase mode, and the slope, and rebuilds the overlay only when they change.
void SpatialSpectrogramView::setBandResponseSettings(const BandResponseSettings& settings)
{
    if (responseModel.hasSettings(settings)) {
        return;
    }
    responseModel.configure(settings);
    cachedBandResponses.reset();
    repaint();
}

/// Changes only message-thread display geometry, balancing any drag before its coordinate system changes.
/// Renderer submissions and pointer handlers both use getPlotBounds, so particles and editing stay aligned.
void SpatialSpectrogramView::setMaximized(const bool shouldBeMaximized)
{
    if (maximized == shouldBeMaximized) {
        return;
    }
    endDrag();
    wheelRemainder = 0.0F;
    maximized = shouldBeMaximized;
    updateCursor(juce::ModifierKeys::getCurrentModifiers());
    repaint();
}

/// Sets the stereo position curve the particles are placed with.
/// A change after the first call shows the curve overlay, which fades out after a few seconds,
/// so adjusting the curve settings shows where each level difference lands.
void SpatialSpectrogramView::setPositionCurve(const plugin_shared::StereoPositionCurve& curve)
{
    if (positionCurveSet && curve == positionCurve) {
        return;
    }
    if (positionCurveSet) {
        positionCurveAge = 0.0;
    }
    positionCurve = curve;
    positionCurveSet = true;
}

/// Takes the position profile to draw and repaints its area when the drawn curve changes.
/// A decaying profile keeps its shape, so it repaints nothing until it fades out.
void SpatialSpectrogramView::setPositionProfile(const PositionProfile& profile)
{
    positionProfile = profile;
    const PositionProfile reach = positionProfileShares(profile, positionProfileRange);
    if (std::ranges::equal(
            reach,
            positionProfileReach,
            [](const float first, const float second) { return juce::approximatelyEqual(first, second); }
        ))
    {
        return;
    }
    positionProfileReach = reach;
    positionProfileSlopes = image_control::positionProfileSlopes(reach);
    if (positionProfileShown) {
        repaint(getPositionProfileBounds().getSmallestIntegerContainer());
    }
}

/// Sets the level range of the position profile in dB below its peak, and draws the newest profile over it.
void SpatialSpectrogramView::setPositionProfileRange(const double decibels)
{
    if (juce::approximatelyEqual(positionProfileRange, decibels)) {
        return;
    }
    positionProfileRange = decibels;
    setPositionProfile(PositionProfile {positionProfile});
    if (positionProfileShown) {
        repaint(getPositionProfileBounds().getSmallestIntegerContainer());
    }
}

/// Shows or hides the position profile over the left end of the plot.
void SpatialSpectrogramView::setPositionProfileShown(const bool shown)
{
    if (positionProfileShown == shown) {
        return;
    }
    positionProfileShown = shown;
    repaint();
}

/// Sets the display refresh rate and the GPU time per frame to show in the top-right corner, or hides them.
/// Only the readout is repainted, and only when its text changes.
void SpatialSpectrogramView::setFrameStatistics(
    const std::optional<double> rate,
    const std::optional<double> gpuMilliseconds
)
{
    const auto rounded = [](const std::optional<double> value, const double steps) {
        return value.has_value() ? std::optional<int>(juce::roundToInt(*value * steps)) : std::nullopt;
    };
    const bool changed = rounded(rate, 1.0) != rounded(framesPerSecond, 1.0)
        || rounded(gpuMilliseconds, 10.0) != rounded(gpuFrameMilliseconds, 10.0);
    framesPerSecond = rate;
    gpuFrameMilliseconds = gpuMilliseconds;
    if (changed) {
        repaint(framesPerSecondArea().getSmallestIntegerContainer());
    }
}

/// Stops or resumes drawing the particles. The view shows that rendering is bypassed while it is.
void SpatialSpectrogramView::setRenderingBypassed(const bool bypassed)
{
    if (renderingBypassed != bypassed) {
        renderingBypassed = bypassed;
        repaint();
    }
}

/// Returns whether the GPU picture is behind the window, as the editor last told the view.
bool SpatialSpectrogramView::isPictureShown() const noexcept
{
    return pictureShown;
}

/// Tells the view whether the GPU picture is behind the window, so the plot must be transparent.
void SpatialSpectrogramView::setPictureShown(const bool shown)
{
    if (pictureShown != shown) {
        pictureShown = shown;
        repaint();
    }
}

/// Tells the view that the GPU renderer could not start, so it can say so in the plot.
void SpatialSpectrogramView::setRenderingUnavailable(const bool unavailable)
{
    if (renderingUnavailable != unavailable) {
        renderingUnavailable = unavailable;
        repaint();
    }
}

/// Opens the plot in everything painted so far,
/// so the particles that the GPU renderer draws behind the window show through,
/// or fills it with the plot background while there is no such picture.
/// The box around the plot is painted over the opening, so its edge is the rounded outline of the plot.
void SpatialSpectrogramView::paint(juce::Graphics& graphics)
{
    const auto plot = getPlotBounds();
    if (pictureShown) {
        plugin_shared::openParticlePlot(graphics, plot.getSmallestIntegerContainer());
    } else {
        graphics.setColour(juce::Colour(plugin_shared::PLOT_BACKGROUND));
        graphics.fillRect(plot.getSmallestIntegerContainer());
    }
    juce::Path plotOutline;
    plotOutline.addRoundedRectangle(plot, SPECTROGRAM_PLOT_CORNER_RADIUS);

    // The box with the rounded plot cut out of it.
    juce::Path box;
    box.addRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
    box.addPath(plotOutline);
    box.setUsingNonZeroWinding(false);
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    graphics.fillPath(box);

    {
        const juce::Graphics::ScopedSaveState clip(graphics);
        graphics.reduceClipRegion(plotOutline);
        paintGrid(graphics);
        paintPositionProfile(graphics);
        const Crossovers crossovers = currentCrossovers();
        paintBands(graphics, crossovers);
        paintBandResponses(graphics, crossovers);
        paintCrossovers(graphics, crossovers);
        paintPositionCurve(graphics);
        paintRenderingStatus(graphics);
    }
    paintAxisLabels(graphics);
    paintFramesPerSecond(graphics);
}

/// Returns the band containing a plot x coordinate, or no band outside the plot's horizontal bounds.
std::optional<std::size_t> SpatialSpectrogramView::bandAt(const float x) const
{
    const auto plot = getPlotBounds();
    if (x < plot.getX() || x > plot.getRight()) {
        return std::nullopt;
    }
    const Crossovers crossovers = currentCrossovers();
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        if (x < frequencyToX(static_cast<double>(crossovers.at(crossover)))) {
            return crossover;
        }
    }
    return BAND_COUNT - 1;
}

/// Returns the crossover whose line is within GRAB_DISTANCE of an x coordinate, if any.
std::optional<std::size_t> SpatialSpectrogramView::crossoverNear(const float x) const
{
    const Crossovers crossovers = currentCrossovers();
    std::optional<std::size_t> nearest;
    float nearestDistance = GRAB_DISTANCE;
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        const float distance = std::abs(frequencyToX(static_cast<double>(crossovers.at(crossover))) - x);
        if (distance <= nearestDistance) {
            nearest = crossover;
            nearestDistance = distance;
        }
    }
    return nearest;
}

/// Returns the crossovers as the processor applies them.
Crossovers SpatialSpectrogramView::currentCrossovers() const
{
    Crossovers crossovers {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        crossovers.at(crossover) = plainValue(crossoverParameters.at(crossover).get());
    }
    return orderCrossovers(crossovers);
}

/// Returns what the overlays show now: the hover highlights, the crossovers, the band widths, the muted bands,
/// the position curve overlay, and the rendering status.
SpectrogramOverlayState SpatialSpectrogramView::currentOverlayState() const
{
    SpectrogramOverlayState state {
        .positionCurve = positionCurve,
        .bandHighlights = bandHighlights,
        .crossoverHighlights = crossoverHighlights,
        .crossovers = currentCrossovers(),
        .mutedBands = mutedBands(),
        .positionCurveOpacity = positionCurveOpacity(),
        .renderingBypassed = renderingBypassed,
        .renderingUnavailable = renderingUnavailable,
        .pictureShown = pictureShown,
    };
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        state.bandWidths.at(band) = bandWidth(band);
    }
    return state;
}

/// Returns which bands the solos mute: the bands that are not soloed while some but not all bands are soloed.
std::array<bool, BAND_COUNT> SpatialSpectrogramView::mutedBands() const
{
    BandSolos soloed {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        soloed.at(band) = soloParameters.at(band).get().getValue() >= 0.5F;
    }
    const BandGains heard = soloGains(soloed);
    std::array<bool, BAND_COUNT> muted {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        muted.at(band) = heard.at(band) < 0.5F;
    }
    return muted;
}

/// Returns the right-anchored frame rate readout area inside the plot's top-right corner.
juce::Rectangle<float> SpatialSpectrogramView::framesPerSecondArea() const
{
    const auto plot = getPlotBounds().reduced(LABEL_INSET);
    const float width = std::min(FPS_LABEL_WIDTH, std::max(0.0F, plot.getWidth()));
    const float top = plot.getY() + LABEL_FONT_HEIGHT + LABEL_INSET;
    return {plot.getRight() - width, top, width, LABEL_FONT_HEIGHT + PILL_PADDING};
}

/// Returns the refresh rate, with the GPU time per frame when it is measured, or nothing while the rate is hidden.
juce::String SpatialSpectrogramView::framesPerSecondText() const
{
    if (!framesPerSecond.has_value()) {
        return {};
    }
    auto text = juce::String(juce::roundToInt(*framesPerSecond)) + " FPS";
    if (gpuFrameMilliseconds.has_value()) {
        text << " | " << juce::String(*gpuFrameMilliseconds, 1) << " ms GPU";
    }
    return text;
}

/// Returns the place of a band's name, centred between its crossover lines at the top of the plot.
juce::Rectangle<float> SpatialSpectrogramView::bandNameArea(const std::size_t band, const Crossovers& crossovers) const
{
    const auto plot = getPlotBounds();
    const float left = band > 0 ? frequencyToX(static_cast<double>(crossovers.at(band - 1))) : plot.getX();
    const float right
        = band < CROSSOVER_COUNT ? frequencyToX(static_cast<double>(crossovers.at(band))) : plot.getRight();
    return {left, plot.getY() + LABEL_INSET, right - left, LABEL_FONT_HEIGHT};
}

/// Returns the pill with the Width of a hovered band, below its name, or below the frame rate where the two would meet.
juce::Rectangle<float> SpatialSpectrogramView::bandWidthLabelBounds(
    const std::size_t band,
    const Crossovers& crossovers
) const
{
    const auto name = bandNameArea(band, crossovers);
    const auto centre = name.getCentre().translated(0.0F, LABEL_FONT_HEIGHT + LABEL_INSET * 2.0F);
    const auto pill = labelPillBounds(widthLabel(bandWidth(band)), centre);
    if (!framesPerSecond.has_value()) {
        return pill;
    }
    const auto rate = plugin_shared::plotReadoutBounds(framesPerSecondText(), framesPerSecondArea());
    return pill.expanded(LABEL_INSET, 0.0F).intersects(rate) ? pill.withY(rate.getBottom() + LABEL_INSET) : pill;
}

/// Returns the band's independent Width target, regardless of its source trims.
double SpatialSpectrogramView::bandWidth(const std::size_t band) const
{
    return static_cast<double>(plainValue(widthParameters.at(band).get()));
}

/// Returns the opacity of the position curve overlay:
/// full for CURVE_HOLD_SECONDS after the curve changes, then fading out over CURVE_FADE_SECONDS.
float SpatialSpectrogramView::positionCurveOpacity() const
{
    if (positionCurveAge <= CURVE_HOLD_SECONDS) {
        return 1.0F;
    }
    return static_cast<float>(std::max(0.0, 1.0 - (positionCurveAge - CURVE_HOLD_SECONDS) / CURVE_FADE_SECONDS));
}

/// Keeps guide label pills at the exposed right side, wholly inside the plot even near the channel edges.
juce::Rectangle<float> SpatialSpectrogramView::positionCurveLabelBounds(
    const float difference,
    const bool leftChannel
) const
{
    const auto plot = getPlotBounds().reduced(LABEL_INSET);
    const auto text = juce::String(juce::roundToInt(difference)) + " dB";
    const float width = std::min(
        plot.getWidth(),
        juce::GlyphArrangement::getStringWidth(plugin_shared::textFont(LABEL_FONT_HEIGHT), text) + PILL_PADDING * 2.0F
    );
    const float height = std::min(plot.getHeight(), LABEL_FONT_HEIGHT + PILL_PADDING);
    const float y = positionCurvePoint(difference, leftChannel).y;
    return juce::Rectangle<float>(plot.getRight() - width, y - height * 0.5F, width, height).constrainedWithin(plot);
}

/// Projects the mapping overlay independently of frequency: zero difference at the right and rising dB to the left.
/// Both channels share the horizontal mapping and mirror about the unchanged stereo-position centre line.
juce::Point<float> SpatialSpectrogramView::positionCurvePoint(const float difference, const bool leftChannel) const
{
    const auto plot = getPlotBounds();
    const float range = positionCurve.edge() * CURVE_RANGE_PER_EDGE;
    const float share = std::clamp(difference / range, 0.0F, 1.0F);
    const float position = positionCurve.position(difference);
    return {
        plot.getRight() - share * plot.getWidth(),
        positionToY(static_cast<double>(leftChannel ? position : -position)),
    };
}

/// Returns the x coordinate of a frequency in the plot.
float SpatialSpectrogramView::frequencyToX(const double frequency) const
{
    const auto plot = getPlotBounds();
    return plot.getX() + static_cast<float>(frequencyToShare(frequency, scale)) * plot.getWidth();
}

/// Returns the y coordinate of a stereo position in the plot, full left at the top.
float SpatialSpectrogramView::positionToY(const double position) const
{
    const auto plot = getPlotBounds();
    const double share = (1.0 - position) * 0.5;
    return plot.getY() + static_cast<float>(share) * plot.getHeight();
}

/// Returns the frequency at an x coordinate in the plot.
double SpatialSpectrogramView::xToFrequency(const float x) const
{
    const auto plot = getPlotBounds();
    return shareToFrequency(static_cast<double>((x - plot.getX()) / plot.getWidth()), scale);
}

/// Paints the band regions: a dark veil over the bands the solos mute,
/// a soft gradient in the band's colour over the hovered band,
/// the band names, and the width of the hovered band in a label pill.
/// Only visible highlights request the response cache, so idle crossover automation builds no geometry.
void SpatialSpectrogramView::paintBands(juce::Graphics& graphics, const Crossovers& crossovers)
{
    const auto plot = getPlotBounds();
    graphics.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));

    const auto muted = mutedBands();
    float left = plot.getX();
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const float right
            = band < CROSSOVER_COUNT ? frequencyToX(static_cast<double>(crossovers.at(band))) : plot.getRight();
        const float highlight = bandHighlights.at(band);
        const juce::Rectangle<float> region(left, plot.getY(), right - left, plot.getHeight());
        if (muted.at(band)) {
            graphics.setColour(juce::Colour(plugin_shared::PLOT_PALETTE.window).withAlpha(MUTED_BAND_ALPHA));
            graphics.fillRect(region);
        }
        if (highlight > 0.0F) {
            const auto colour = bandResponses(crossovers).colours.at(band);
            graphics.setGradientFill(
                juce::ColourGradient(
                    colour.withAlpha(BAND_HOVER_ALPHA * highlight),
                    region.getTopLeft(),
                    colour.withAlpha(0.0F),
                    region.getBottomLeft(),
                    false
                )
            );
            graphics.fillRect(region);
        }

        graphics.setColour(
            juce::Colour(plugin_shared::PLOT_PALETTE.text)
                .withAlpha(BAND_LABEL_ALPHA + (1.0F - BAND_LABEL_ALPHA) * highlight)
        );
        graphics.drawText(bandName(band), bandNameArea(band, crossovers), juce::Justification::centred);
        if (highlight > 0.0F) {
            const auto centre = bandWidthLabelBounds(band, crossovers).getCentre();
            paintLabelPill(graphics, widthLabel(bandWidth(band)), centre, highlight);
        }
        left = right;
    }
}

/// Rebuilds fixed response fills, stroke outlines, and band colours only when their projection changes.
/// Each sampled frequency evaluates the realized magnitudes of all four bands once.
const SpectrogramBandResponses& SpatialSpectrogramView::bandResponses(const Crossovers& crossovers)
{
    const auto plot = getPlotBounds();
    if (cachedBandResponses.has_value() && cachedBandResponses->plot == plot && cachedBandResponses->scale == scale
        && sameCrossovers(cachedBandResponses->crossovers, crossovers))
    {
        return *cachedBandResponses;
    }

    auto& responses = cachedBandResponses.emplace();
    responses.plot = plot;
    responses.scale = scale;
    responses.crossovers = crossovers;
    ++bandResponseBuilds;
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        responses.colours.at(band) = bandColour(band, crossovers);
    }
    if (plot.isEmpty()) {
        return responses;
    }

    const float baseline = plot.getBottom();
    const float height = plot.getHeight() * RESPONSE_HEIGHT_SHARE;
    const auto appendPoint = [&](const float pixel, const bool first) {
        const double frequency = xToFrequency(pixel);
        const auto magnitudes = responseModel.magnitudes(frequency, crossovers);
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const auto response = static_cast<float>(magnitudes.at(band));
            const float level = baseline - response * height;
            auto& curve = responses.fills.at(band);
            if (first) {
                curve.startNewSubPath(pixel, level);
            } else {
                curve.lineTo(pixel, level);
            }
        }
    };
    appendPoint(plot.getX(), true);
    const int steps = static_cast<int>(std::ceil(plot.getWidth() / RESPONSE_STEP_PIXELS));
    for (int step = 1; step < steps; ++step) {
        appendPoint(plot.getX() + static_cast<float>(step) * RESPONSE_STEP_PIXELS, false);
    }
    // Include the exact right endpoint even when the width is not a multiple of the sample spacing.
    appendPoint(plot.getRight(), false);
    const juce::PathStrokeType stroke(RESPONSE_LINE_THICKNESS, juce::PathStrokeType::curved);
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        auto& fill = responses.fills.at(band);
        stroke.createStrokedPath(responses.strokes.at(band), fill);
        fill.lineTo(plot.getRight(), baseline);
        fill.lineTo(plot.getX(), baseline);
        fill.closeSubPath();
    }
    return responses;
}

/// Paints the response of every band as a curve while a band is hovered, so their overlaps at the crossovers show:
/// the hovered band brightest with a soft fill under its curve, and the other bands as faint lines.
/// A band's response is the target magnitude of its crossover filters, one at full height.
void SpatialSpectrogramView::paintBandResponses(juce::Graphics& graphics, const Crossovers& crossovers)
{
    const float strongest = *std::ranges::max_element(bandHighlights);
    if (strongest <= 0.0F) {
        return;
    }
    const auto& responses = bandResponses(crossovers);
    const auto plot = responses.plot;
    const float baseline = plot.getBottom();
    const float height = plot.getHeight() * RESPONSE_HEIGHT_SHARE;
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const auto colour = responses.colours.at(band);
        const float highlight = bandHighlights.at(band);
        if (highlight > 0.0F) {
            graphics.setGradientFill(
                juce::ColourGradient(
                    colour.withAlpha(RESPONSE_FILL_ALPHA * highlight),
                    {plot.getX(), baseline - height},
                    colour.withAlpha(0.0F),
                    {plot.getX(), baseline},
                    false
                )
            );
            graphics.fillPath(responses.fills.at(band));
        }
        const float alpha
            = NEIGHBOUR_RESPONSE_ALPHA * strongest + (RESPONSE_LINE_ALPHA - NEIGHBOUR_RESPONSE_ALPHA) * highlight;
        graphics.setColour(colour.withAlpha(alpha));
        graphics.fillPath(responses.strokes.at(band));
    }
}

/// Keeps the complete frequency pill within the plot, flipping to the left when the line is near the right edge.
juce::Rectangle<float> SpatialSpectrogramView::crossoverLabelBounds(const std::size_t crossover) const
{
    const auto plot = getPlotBounds();
    const auto crossovers = currentCrossovers();
    const auto label = formatFrequency(crossovers.at(crossover));
    const float width = std::min(
        plot.getWidth(),
        juce::GlyphArrangement::getStringWidth(plugin_shared::textFont(LABEL_FONT_HEIGHT), label) + PILL_PADDING * 2.0F
    );
    const float height = LABEL_FONT_HEIGHT + PILL_PADDING;
    const float lineX = frequencyToX(static_cast<double>(crossovers.at(crossover)));
    const float rightX = lineX + LABEL_INSET;
    const float preferredX = rightX + width <= plot.getRight() ? rightX : lineX - LABEL_INSET - width;
    const float left = std::clamp(preferredX, plot.getX(), plot.getRight() - width);
    const float axisSpace = maximized ? FREQUENCY_GUTTER + LABEL_INSET : 0.0F;
    return {left, plot.getBottom() - LABEL_FONT_HEIGHT - LABEL_INSET - height * 0.5F - axisSpace, width, height};
}

/// Paints the crossover lines, faint at rest, with a layered glow and a brighter line while hovered or dragged,
/// and their frequencies in label pills that brighten with them.
void SpatialSpectrogramView::paintCrossovers(juce::Graphics& graphics, const Crossovers& crossovers) const
{
    const auto plot = getPlotBounds();
    const auto lineColour = juce::Colour(plugin_shared::PLOT_PALETTE.caution);
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        const float x = frequencyToX(static_cast<double>(crossovers.at(crossover)));
        const float highlight = crossoverHighlights.at(crossover);
        if (highlight > 0.0F) {
            // Wide faint strokes under narrower stronger ones give the line a soft glow.
            for (int layer = 1; layer <= CROSSOVER_GLOW_LAYERS; ++layer) {
                const float spread = static_cast<float>(layer) / static_cast<float>(CROSSOVER_GLOW_LAYERS);
                graphics.setColour(lineColour.withAlpha(CROSSOVER_GLOW_ALPHA * highlight * (1.0F - spread)));
                graphics.drawLine(x, plot.getY(), x, plot.getBottom(), CROSSOVER_GLOW_THICKNESS * spread * highlight);
            }
        }
        graphics.setColour(lineColour.withAlpha(CROSSOVER_ALPHA + (1.0F - CROSSOVER_ALPHA) * highlight));
        graphics.drawLine(
            x,
            plot.getY(),
            x,
            plot.getBottom(),
            CROSSOVER_THICKNESS + (CROSSOVER_ACTIVE_THICKNESS - CROSSOVER_THICKNESS) * highlight
        );
        const auto label = formatFrequency(crossovers.at(crossover));
        const auto labelCentre = crossoverLabelBounds(crossover).getCentre();
        paintLabelPill(
            graphics, label, labelCentre, CROSSOVER_LABEL_ALPHA + (1.0F - CROSSOVER_LABEL_ALPHA) * highlight, lineColour
        );
    }
}

/// Selects immutable scale-specific ticks shared by grid lines and axis labels without changing frequency projection.
std::span<const double> SpatialSpectrogramView::gridFrequencies() const
{
    switch (scale) {
        case FrequencyScale::logarithmic:
            return LOG_GRID_FREQUENCIES;
        case FrequencyScale::mel:
            return MEL_GRID_FREQUENCIES;
    }
    return LOG_GRID_FREQUENCIES;
}

/// Keeps outside frequency labels in their original gutter, or inside pills clear of the position-axis corner.
juce::Rectangle<float> SpatialSpectrogramView::frequencyAxisLabelBounds(const double frequency) const
{
    const auto plot = getPlotBounds();
    const float left = maximized ? plot.getX() + LABEL_INSET * 2.0F + POSITION_AXIS_LABEL_WIDTH : 0.0F;
    const float right = maximized ? plot.getRight() - LABEL_INSET : static_cast<float>(getWidth());
    // Inside pills use their actual text width so endpoint glyphs can sit close to the plot edge.
    const float preferredWidth = maximized
        ? juce::GlyphArrangement::getStringWidth(
              plugin_shared::textFont(LABEL_FONT_HEIGHT), formatGridFrequency(frequency)
          ) + PILL_PADDING * 2.0F
        : FREQUENCY_LABEL_WIDTH;
    const float width = std::min(preferredWidth, std::max(0.0F, right - left));
    const float height = maximized ? LABEL_FONT_HEIGHT + PILL_PADDING : FREQUENCY_GUTTER;
    const float top = maximized ? plot.getBottom() - LABEL_INSET - height : plot.getBottom();
    return {
        std::clamp(frequencyToX(frequency) - width * 0.5F, left, std::max(left, right - width)), top, width, height
    };
}

/// Clamps inside L/C/R pills to the plot while preserving the standard outside-axis text alignment.
juce::Rectangle<float> SpatialSpectrogramView::positionAxisLabelBounds(const double position) const
{
    const float y = positionToY(position);
    if (!maximized) {
        return {0.0F, y - LABEL_FONT_HEIGHT * 0.5F, PLOT_SIDE_INSET - LABEL_INSET, LABEL_FONT_HEIGHT};
    }
    const auto plot = getPlotBounds().reduced(LABEL_INSET);
    const float height = LABEL_FONT_HEIGHT + PILL_PADDING;
    return {
        plot.getX(),
        std::clamp(y - height * 0.5F, plot.getY(), std::max(plot.getY(), plot.getBottom() - height)),
        POSITION_AXIS_LABEL_WIDTH,
        height
    };
}

/// Returns the frequencies with a grid line.
/// The last label stands at the end of the axis, where the edge of the plot is the line.
std::span<const double> SpatialSpectrogramView::gridLineFrequencies() const
{
    const auto frequencies = gridFrequencies();
    return frequencies.first(frequencies.size() - 1);
}

/// Paints standard gutter labels or subtle background-backed axis overlays inside the maximized plot.
/// These are paint-only labels, so the full plot remains available for hover, wheel, and drag input.
void SpatialSpectrogramView::paintAxisLabels(juce::Graphics& graphics) const
{
    graphics.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
    graphics.setColour(juce::Colour(plugin_shared::activePalette().text).withAlpha(AXIS_LABEL_ALPHA));
    std::optional<juce::Rectangle<float>> previousLabel;
    const auto frequencies = gridFrequencies();
    const auto lastLabel = frequencyAxisLabelBounds(frequencies.back());
    for (const double frequency : frequencies) {
        const auto text = formatGridFrequency(frequency);
        const auto label = frequencyAxisLabelBounds(frequency);
        // Keep all grid lines but omit crowded labels in either layout, reserving space for the upper endpoint.
        const auto spacedLabel = label.expanded(LABEL_INSET, 0.0F);
        if ((previousLabel.has_value() && spacedLabel.intersects(*previousLabel))
            || (frequency < frequencies.back() && spacedLabel.intersects(lastLabel)))
        {
            continue;
        }
        previousLabel = label;
        if (maximized) {
            paintLabelPill(graphics, text, label.getCentre(), AXIS_LABEL_ALPHA);
        } else {
            graphics.drawText(text, label, juce::Justification::centred);
        }
    }
    for (std::size_t index = 0; index < GRID_POSITIONS.size(); ++index) {
        const juce::String text(GRID_POSITION_LABELS.at(index));
        if (text.isEmpty()) {
            continue;
        }
        const auto label = positionAxisLabelBounds(GRID_POSITIONS.at(index));
        if (maximized) {
            paintLabelPill(graphics, text, label.getCentre(), AXIS_LABEL_ALPHA);
        } else {
            graphics.drawText(text, label, juce::Justification::centredRight);
        }
    }
}

/// Paints the display refresh rate at the right of the plot, below the row of the band names, when it is shown.
void SpatialSpectrogramView::paintFramesPerSecond(juce::Graphics& graphics) const
{
    if (!framesPerSecond.has_value()) {
        return;
    }
    plugin_shared::paintPlotReadout(graphics, framesPerSecondText(), framesPerSecondArea());
}

/// Says in the middle of the plot why no particles are drawn: rendering is bypassed, or the GPU renderer failed.
void SpatialSpectrogramView::paintRenderingStatus(juce::Graphics& graphics) const
{
    if (!renderingBypassed && !renderingUnavailable) {
        return;
    }
    const auto* text = renderingUnavailable ? "GPU rendering unavailable" : "Rendering bypassed";
    graphics.setFont(plugin_shared::textFont(STATUS_FONT_HEIGHT));
    graphics.setColour(juce::Colour(plugin_shared::PLOT_PALETTE.text).withAlpha(STATUS_ALPHA));
    graphics.drawText(text, getPlotBounds(), juce::Justification::centred);
}

/// Paints the levels of the position profile as faint lines in its own colour, which tells them from the grid,
/// with their distance from the peak in dB at the bottom.
void SpatialSpectrogramView::paintPositionProfileTicks(juce::Graphics& graphics) const
{
    const auto area = getPositionProfileBounds();
    const auto accent = juce::Colour(plugin_shared::PLOT_PALETTE.accent);
    const auto font = plugin_shared::textFont(POSITION_PROFILE_TICK_FONT_HEIGHT);
    graphics.setFont(font);
    // The maximized plot has the R label in its lower left corner.
    const float bottom = (maximized ? positionAxisLabelBounds(-1.0).getY() : area.getBottom()) - LABEL_INSET;
    for (const auto& tick : positionProfileTicks(positionProfileRange, area.getWidth())) {
        const float x = area.getX() + tick.share * area.getWidth();
        graphics.setColour(accent.withAlpha(POSITION_PROFILE_TICK_ALPHA));
        graphics.fillRect(juce::Rectangle<float> {std::round(x), area.getY(), 1.0F, area.getHeight()});
        if (tick.labelled) {
            const juce::String text(juce::roundToInt(tick.decibels));
            const float width = std::ceil(juce::GlyphArrangement::getStringWidth(font, text));
            const juce::Rectangle<float> label(width, POSITION_PROFILE_TICK_FONT_HEIGHT);
            graphics.setColour(accent.withAlpha(POSITION_PROFILE_LINE_ALPHA));
            graphics.drawText(
                text,
                label.withPosition(std::max(area.getX() + 1.0F, x - width - 1.0F), bottom - label.getHeight()),
                juce::Justification::centred,
                false
            );
        }
    }
}

/// Paints the position profile as a translucent filled curve, so what lies under it stays visible.
void SpatialSpectrogramView::paintPositionProfile(juce::Graphics& graphics) const
{
    if (!positionProfileShown) {
        return;
    }
    paintPositionProfileTicks(graphics);
    const auto accent = juce::Colour(plugin_shared::PLOT_PALETTE.accent);
    graphics.setColour(accent.withAlpha(POSITION_PROFILE_FILL_ALPHA));
    graphics.fillPath(positionProfilePath());
    graphics.setColour(accent.withAlpha(POSITION_PROFILE_LINE_ALPHA));
    graphics.strokePath(positionProfileLine(), juce::PathStrokeType(POSITION_PROFILE_LINE_THICKNESS));
}

/// Paints the frequency and position grid lines inside the plot.
void SpatialSpectrogramView::paintGrid(juce::Graphics& graphics) const
{
    const auto plot = getPlotBounds();
    const auto lineColour = juce::Colour(plugin_shared::PLOT_PALETTE.text);
    graphics.setColour(lineColour.withAlpha(GRID_ALPHA));
    for (const double frequency : gridLineFrequencies()) {
        graphics.drawVerticalLine(juce::roundToInt(frequencyToX(frequency)), plot.getY(), plot.getBottom());
    }
    for (std::size_t index = 0; index < GRID_POSITIONS.size(); ++index) {
        graphics.setColour(lineColour.withAlpha(index == CENTRE_POSITION_INDEX ? CENTRE_LINE_ALPHA : GRID_ALPHA));
        const float y = positionToY(GRID_POSITIONS.at(index));
        graphics.drawHorizontalLine(juce::roundToInt(y), plot.getX(), plot.getRight());
    }
}

/// Paints the position curve overlay while it shows after a curve change.
/// Guide lines on both halves mark where common level differences land, labelled in dB at the right,
/// with the pan midpoint and edge brighter.
/// The curve itself runs from the centre line towards both edges,
/// with the level difference along the centre line, from 0 dB at the right to 1.5 times the pan edge at the left.
void SpatialSpectrogramView::paintPositionCurve(juce::Graphics& graphics) const
{
    const float opacity = positionCurveOpacity();
    if (opacity <= 0.0F) {
        return;
    }
    const auto plot = getPlotBounds();
    const auto guideColour = juce::Colour(plugin_shared::PLOT_PALETTE.text);
    const auto settingColour = juce::Colour(plugin_shared::PLOT_PALETTE.caution);
    // The settings are labelled first, so the other guides skip labels that would overlap them.
    const std::array labelledDifferences {positionCurve.midpoint(), positionCurve.edge()};
    std::vector<juce::Rectangle<float>> labels;
    const auto paintGuide = [&](const float difference, const bool setting, const bool labelled) {
        const auto colour = setting ? settingColour : guideColour;
        const float alpha = (setting ? CURVE_SETTING_ALPHA : CURVE_GUIDE_ALPHA) * opacity;
        for (const bool leftChannel : {true, false}) {
            const float y = positionCurvePoint(difference, leftChannel).y;
            graphics.setColour(colour.withAlpha(alpha));
            graphics.drawHorizontalLine(juce::roundToInt(y), plot.getX(), plot.getRight());
            if (!labelled) {
                continue;
            }
            const auto label = positionCurveLabelBounds(difference, leftChannel);
            const bool overlaps
                = std::ranges::any_of(labels, [&label](const auto& other) { return label.intersects(other); });
            if (setting || !overlaps) {
                labels.push_back(label);
                paintLabelPill(
                    graphics, juce::String(juce::roundToInt(difference)) + " dB", label.getCentre(), opacity, colour
                );
            }
        }
    };
    for (const float difference : labelledDifferences) {
        paintGuide(difference, true, true);
    }
    for (const float difference : CURVE_GUIDE_DIFFERENCES) {
        if (!std::ranges::contains(labelledDifferences, difference)) {
            paintGuide(difference, false, true);
        }
    }

    const float range = positionCurve.edge() * CURVE_RANGE_PER_EDGE;
    for (const bool leftChannel : {true, false}) {
        juce::Path curve;
        curve.startNewSubPath(positionCurvePoint(0.0F, leftChannel));
        const int steps = static_cast<int>(std::ceil(plot.getWidth() / CURVE_STEP_PIXELS));
        for (int step = 1; step < steps; ++step) {
            const float difference = static_cast<float>(step) * CURVE_STEP_PIXELS / plot.getWidth() * range;
            curve.lineTo(positionCurvePoint(difference, leftChannel));
        }
        curve.lineTo(positionCurvePoint(range, leftChannel));
        graphics.setColour(settingColour.withAlpha(CURVE_LINE_ALPHA * opacity));
        graphics.strokePath(curve, juce::PathStrokeType(CURVE_LINE_THICKNESS));
    }

    // The dB ticks along the centre line, the level difference axis of the curve.
    float tick = CURVE_TICK_DECIBELS;
    while (range / tick > static_cast<float>(CURVE_MAX_TICKS)) {
        tick += CURVE_TICK_DECIBELS;
    }
    const float centreY = positionToY(0.0);
    for (int index = 1; static_cast<float>(index) * tick < range; ++index) {
        const float difference = static_cast<float>(index) * tick;
        const float x = positionCurvePoint(difference, true).x;
        paintLabelPill(graphics, juce::String(juce::roundToInt(difference)), {x, centreY}, opacity, guideColour);
    }
}

}  // namespace esgrove::image_control
