/// Implements ScopePlot: the panes of each layout, the guides and labels of each display,
/// the filled line of the position histogram, the Mid/Side history lanes,
/// the status text, and the selection of a quadrant.

#include "scope/ScopePlot.h"

#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/particles/ParticleColours.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "plugin-shared/ui/PlotReadout.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeAnalysis.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopeHistory.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <functional>
#include <numbers>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::ms_control
{
namespace
{
/// Opacity of the guide lines over the plot.
constexpr float GUIDE_ALPHA {0.16F};
/// Opacity of the labels over the plot.
constexpr float LABEL_ALPHA {0.6F};
/// Opacity of the status text.
constexpr float STATUS_ALPHA {0.8F};
/// Height of the label text.
constexpr float LABEL_FONT_HEIGHT {11.0F};
/// Height of the status text.
constexpr float STATUS_FONT_HEIGHT {14.0F};
/// Width of the box a label is centred in.
constexpr float LABEL_WIDTH {36.0F};
/// Height of the box a label is centred in.
constexpr float LABEL_HEIGHT {14.0F};
/// Distance of a label from the edge of the plot or from the guide it names.
constexpr float LABEL_INSET {4.0F};
/// Smallest number of labels that a small pane shows.
constexpr std::size_t LEAST_LABELS {3};
/// Distance from a guide line to the centre of the label beside it.
constexpr float LABEL_BESIDE {14.0F};
/// Distance from a level guide to the centre of the label below it.
constexpr float LABEL_BELOW {8.0F};
/// Distance from a point of a half disc to the centre of the label outside it, along each axis.
constexpr float LABEL_OUTSIDE {10.0F};
/// Distance between the level guides, in dB.
constexpr int LEVEL_GUIDE_DB {12};
/// Smallest distance between two labelled level guides, in pixels.
constexpr float MIN_LEVEL_LABEL_DISTANCE {24.0F};
/// Width of the frame rate, which fits "240 FPS" and its background.
constexpr float FRAME_RATE_WIDTH {56.0F};
/// Readout that explains why the plot shows Side while both channels play the same.
constexpr auto SIDE_SOLO_TEXT {"Side solo"};
/// Opacity of the lines between the quadrants of the grid.
constexpr float SEPARATOR_ALPHA {0.4F};
/// Opacity of the outline of the selected quadrant.
constexpr float SELECTION_ALPHA {0.35F};
/// Distance of the selection outline from the edges of its quadrant.
constexpr float SELECTION_INSET {2.0F};
/// Stroke width of the selection outline.
constexpr float SELECTION_THICKNESS {1.0F};
/// Most lines of the status text.
constexpr int STATUS_LINES {3};
/// Number of displays in a row of the grid.
constexpr std::size_t GRID_COLUMNS {2};
/// Ratio of width to height above which the grid is one row, because its displays are then larger than in two rows.
constexpr float ONE_ROW_ASPECT {2.0F};
/// Gap between the two lanes of the history.
constexpr float LANE_GAP {2.0F};
/// Stroke width of the history traces.
constexpr float TRACE_THICKNESS {1.5F};
/// Opacity of the level range behind the history traces.
constexpr float ENVELOPE_ALPHA {0.28F};
/// Share of the trace colour in the filled lanes of Solid layers, over the background of the plot.
constexpr float FILL_SHARE {0.7F};
/// Opacity of the area below the line of the position histogram, whose guides show through.
constexpr float HISTOGRAM_FILL_ALPHA {0.35F};
/// Colours along the level axis of the position histogram, enough to follow the level palette.
constexpr int LEVEL_GRADIENT_STEPS {32};

/// The two lanes of the Mid/Side history in its pane.
struct HistoryLanes final {
    /// The upper lane.
    juce::Rectangle<float> mid;
    /// The lower lane.
    juce::Rectangle<float> side;
};

/// Returns a palette colour of the plot, which is dark in every theme.
juce::Colour plotColour(const juce::uint32 colour, const float alpha)
{
    return juce::Colour(colour).withAlpha(alpha);
}

/// Returns a colour in linear light as a colour of the screen.
juce::Colour screenColour(const plugin_shared::LinearColour& colour)
{
    const auto encoded = plugin_shared::toSrgb(colour);
    return juce::Colour::fromFloatRGBA(encoded.red, encoded.green, encoded.blue, 1.0F);
}

/// Splits a pane into the lanes of the history.
HistoryLanes historyLanes(juce::Rectangle<float> area)
{
    const auto mid = area.removeFromTop((area.getHeight() - LANE_GAP) * 0.5F);
    return {.mid = mid, .side = area.withTrimmedTop(LANE_GAP)};
}

/// Returns a label centred on a point, moved inside an area it would leave.
ScopeLabel labelAt(const juce::String& text, const juce::Point<float> centre, const juce::Rectangle<float> area)
{
    return {
        .text = text,
        .bounds = juce::Rectangle<float>(LABEL_WIDTH, LABEL_HEIGHT)
                      .withCentre(centre)
                      .constrainedWithin(area.reduced(LABEL_INSET)),
    };
}

/// Returns the labels without those that touch an earlier one, which happens in a small pane.
/// A pane with room for only one or two has none, because they would explain nothing without the others.
std::vector<ScopeLabel> labelsWithRoom(const std::vector<ScopeLabel>& labels)
{
    std::vector<ScopeLabel> kept;
    kept.reserve(labels.size());
    for (const auto& label : labels) {
        const auto touches = [&label](const ScopeLabel& other) { return label.bounds.intersects(other.bounds); };
        if (std::ranges::none_of(kept, touches)) {
            kept.push_back(label);
        }
    }
    if (kept.size() < LEAST_LABELS) {
        kept.clear();
    }
    return kept;
}

/// Returns the distance in dB between the labelled guide levels,
/// the smallest multiple of LEVEL_GUIDE_DB with room for a label at a scale of pixels per dB.
int labelledLevelStep(const float pixelsPerDecibel)
{
    int step = LEVEL_GUIDE_DB;
    while (static_cast<float>(step) * pixelsPerDecibel < MIN_LEVEL_LABEL_DISTANCE) {
        step += LEVEL_GUIDE_DB;
    }
    return step;
}

/// Returns a half circle over an origin, from its left end to its right end.
juce::Path halfCircle(const juce::Point<float> origin, const float radius)
{
    juce::Path arc;
    arc.addCentredArc(
        origin.x,
        origin.y,
        radius,
        radius,
        0.0F,
        -juce::MathConstants<float>::halfPi,
        juce::MathConstants<float>::halfPi,
        true
    );
    return arc;
}

/// Returns the colour of one stretch of the history: by the level of its lane,
/// by the spectral centre at that time, or by the correlation at that time.
/// A stretch whose colour is unknown is grey.
juce::Colour historyColour(
    const plugin_shared::HistoryBin<SCOPE_READING_COUNT>& bin,
    const ScopeColours colours,
    const std::size_t reading
)
{
    const auto fallback = juce::Colour(plugin_shared::PLOT_PALETTE.textSecondary);
    switch (colours) {
        case ScopeColours::level:
            break;
        case ScopeColours::frequency: {
            const auto& frequency = bin.readings.at(CENTRE_FREQUENCY_READING);
            return frequency.available ? screenColour(scopeFrequencyColour(static_cast<double>(frequency.last)))
                                       : fallback;
        }
        case ScopeColours::phase: {
            const auto& correlation = bin.readings.at(CORRELATION_READING);
            return correlation.available ? screenColour(plugin_shared::phaseColour(correlation.last)) : fallback;
        }
    }
    return screenColour(scopeLevelColour(juce::Decibels::decibelsToGain(bin.readings.at(reading).maximum)));
}

/// Returns whether a display draws particles. The plot paints the others itself.
bool drawsParticles(const ScopeDisplay display)
{
    return display != ScopeDisplay::midSideHistory && display != ScopeDisplay::positionHistogram;
}

/// Returns the level colours over the height of an area that shows a meter range.
juce::ColourGradient levelGradient(const juce::Rectangle<float> area, const plugin_shared::MeterRange range)
{
    const auto colourAt = [range](const float share) {
        const float decibels = juce::jmap(share, static_cast<float>(range.minDb), static_cast<float>(range.maxDb));
        return screenColour(scopeLevelColour(juce::Decibels::decibelsToGain(decibels)));
    };
    auto gradient = juce::ColourGradient::vertical(colourAt(0.0F), area.getBottom(), colourAt(1.0F), area.getY());
    for (int step = 1; step < LEVEL_GRADIENT_STEPS; ++step) {
        const float share = static_cast<float>(step) / static_cast<float>(LEVEL_GRADIENT_STEPS);
        gradient.addColour(static_cast<double>(share), colourAt(share));
    }
    return gradient;
}

/// Returns the frequency or phase colours of the content over the width of an area.
/// Positions without content take the colours between their neighbours.
juce::ColourGradient contentGradient(
    const juce::Rectangle<float> area,
    const ScopeHistogramBins& bins,
    const ScopeColours colours
)
{
    juce::ColourGradient gradient;
    gradient.point1 = area.getTopLeft();
    gradient.point2 = area.getTopRight();
    for (std::size_t place = 0; place < bins.size(); ++place) {
        const auto& bin = bins.at(place);
        if (bin.level > 0.0F) {
            const auto colour = colours == ScopeColours::frequency
                ? scopeFrequencyColour(static_cast<double>(bin.frequency))
                : plugin_shared::phaseColour(bin.coherence);
            gradient.addColour(static_cast<double>(place) / static_cast<double>(bins.size() - 1), screenColour(colour));
        }
    }
    return gradient;
}
}  // namespace

/// Creates an empty plot with the actions of its double clicks and of a changed selection.
ScopePlot::ScopePlot(
    std::function<void(std::size_t quadrant)> expansionToggled,
    std::function<void()> selectionChanged
) :
    onExpansionToggled(std::move(expansionToggled)),
    onSelectionChanged(std::move(selectionChanged))
{
    setComponentID("scope-plot");
    setAccessible(false);
}

/// Returns the place of the frame rate in the top right corner of the plot, below the row of the labels there.
juce::Rectangle<float> ScopePlot::getFrameRateArea() const
{
    auto area = getLocalBounds().toFloat().reduced(LABEL_INSET);
    area.removeFromTop(LABEL_HEIGHT);
    return area.removeFromTop(LABEL_HEIGHT).removeFromRight(FRAME_RATE_WIDTH);
}

/// Returns the place of the readout of a soloed Side at the left edge of the plot, across from the frame rate.
juce::Rectangle<float> ScopePlot::getSideSoloArea() const
{
    auto area = getLocalBounds().toFloat().reduced(LABEL_INSET);
    area.removeFromTop(LABEL_HEIGHT);
    const auto row = area.removeFromTop(LABEL_HEIGHT);
    return plugin_shared::plotReadoutBounds(SIDE_SOLO_TEXT, row).withX(row.getX());
}

/// Returns the labels of a pane, which all lie inside it: the names of the channels, of Mid and Side,
/// and of the ends of the axes, and the guide levels where there is room for them.
/// A label that touches another one or a shown readout is left out.
std::vector<ScopeLabel> ScopePlot::getLabels(const ScopePane& pane) const
{
    const auto area = paneArea(pane);
    const auto fit = fitScopeDisplay(pane.viewport, pane.display);
    const auto radius = static_cast<float>(fit.radius * getHeight());
    const juce::Point<float> origin {
        fit.originX * static_cast<float>(getWidth()),
        fit.originY * static_cast<float>(getHeight()),
    };
    const auto decibelSpan = static_cast<float>(meterRange.maxDb - meterRange.minDb);
    std::vector<ScopeLabel> labels;
    switch (pane.display) {
        case ScopeDisplay::lissajous: {
            // The labels stand beside their lines.
            const auto square = juce::Rectangle<float>(radius * 2.0F, radius * 2.0F).withCentre(origin);
            labels.push_back(labelAt("L", square.getTopLeft().translated(LABEL_BESIDE * 2.0F, 0.0F), square));
            labels.push_back(labelAt("R", square.getTopRight().translated(LABEL_BESIDE * -2.0F, 0.0F), square));
            labels.push_back(labelAt("M", {origin.x + LABEL_BESIDE, square.getY()}, square));
            labels.push_back(labelAt("S", {square.getRight(), origin.y - LABEL_BESIDE}, square));
            break;
        }
        case ScopeDisplay::polarSample:
        case ScopeDisplay::polarLevel: {
            // The labels stand outside the half disc at the end of their lines.
            const float diagonal = radius / std::numbers::sqrt2_v<float> + LABEL_OUTSIDE;
            const float side = radius - LABEL_OUTSIDE;
            labels.push_back(labelAt("L", origin.translated(-diagonal, -diagonal), area));
            labels.push_back(labelAt("M", origin.translated(0.0F, -radius - LABEL_OUTSIDE), area));
            labels.push_back(labelAt("R", origin.translated(diagonal, -diagonal), area));
            labels.push_back(labelAt("S", origin.translated(-side, LABEL_OUTSIDE), area));
            labels.push_back(labelAt("S", origin.translated(side, LABEL_OUTSIDE), area));
            if (pane.display == ScopeDisplay::polarLevel) {
                const int step = labelledLevelStep(radius / decibelSpan);
                for (const int decibels : guideLevels()) {
                    const float ring
                        = radius * plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
                    // The innermost rings leave no room above the origin.
                    if (decibels % step == 0 && ring >= LABEL_HEIGHT) {
                        const auto centre = origin.translated(LABEL_BESIDE, LABEL_BELOW - ring);
                        labels.push_back(labelAt(juce::String(decibels), centre, area));
                    }
                }
            }
            break;
        }
        case ScopeDisplay::midSideHistory: {
            const auto [mid, side] = historyLanes(area);
            const auto span = juce::String(juce::roundToInt(settings.historySeconds)) + " s";
            labels.push_back(labelAt("Mid", mid.getBottomLeft(), mid));
            labels.push_back(labelAt("Side", side.getBottomLeft(), side));
            labels.push_back(labelAt(span, side.getBottomRight(), side));
            break;
        }
        case ScopeDisplay::positionHistogram: {
            const int step = labelledLevelStep(area.getHeight() / decibelSpan);
            for (const int decibels : guideLevels()) {
                const float proportion = plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
                const float y = area.getBottom() - proportion * area.getHeight();
                // The names of the axis stand in the bottom row.
                const float labelBottom = y + LABEL_BELOW + LABEL_HEIGHT * 0.5F;
                if (decibels % step == 0 && labelBottom <= area.getBottom() - LABEL_HEIGHT - LABEL_INSET) {
                    labels.push_back(labelAt(juce::String(decibels), {area.getX(), y + LABEL_BELOW}, area));
                }
            }
            labels.push_back(labelAt("L", area.getBottomLeft(), area));
            labels.push_back(labelAt("C", {area.getCentreX(), area.getBottom()}, area));
            labels.push_back(labelAt("R", area.getBottomRight(), area));
            break;
        }
    }
    labels = labelsWithRoom(labels);
    if (framesPerSecond.has_value()) {
        std::erase_if(labels, [rate = getFrameRateArea()](const ScopeLabel& label) {
            return label.bounds.intersects(rate);
        });
    }
    if (sideSoloed) {
        std::erase_if(labels, [solo = getSideSoloArea()](const ScopeLabel& label) {
            return label.bounds.intersects(solo);
        });
    }
    return labels;
}

/// Returns the shown displays with their place in the plot at its current size:
/// one over the whole plot, or the quadrants of the grid from the top left to the bottom right.
/// A wide, low plot has them in one row.
std::vector<ScopePane> ScopePlot::getPanes() const
{
    const float aspect
        = getLocalBounds().isEmpty() ? 1.0F : static_cast<float>(getWidth()) / static_cast<float>(getHeight());
    const auto height = static_cast<float>(getHeight());
    if (settings.layout == ScopeLayout::single) {
        return {
            {.display = settings.display, .viewport = {.plotAspect = aspect, .plotHeight = height}},
        };
    }
    std::vector<ScopePane> panes;
    panes.reserve(SCOPE_QUADRANT_COUNT);
    const std::size_t columns = gridColumns();
    const float paneWidth = 1.0F / static_cast<float>(columns);
    const float paneHeight = static_cast<float>(columns) / static_cast<float>(SCOPE_QUADRANT_COUNT);
    for (std::size_t quadrant = 0; quadrant < SCOPE_QUADRANT_COUNT; ++quadrant) {
        const std::size_t row = quadrant / columns;
        panes.push_back({
            .display = settings.gridDisplays.at(quadrant),
            .viewport = {
                .x = static_cast<float>(quadrant % columns) * paneWidth,
                .y = static_cast<float>(row) * paneHeight,
                .width = paneWidth,
                .height = paneHeight,
                .plotAspect = aspect,
                .plotHeight = height,
            },
        });
    }
    return panes;
}

/// Returns the quadrant that the title row and the keys act on in the grid.
std::size_t ScopePlot::getSelectedQuadrant() const noexcept
{
    return selectedQuadrant;
}

/// Returns the quadrant of the grid under a position of the plot.
std::size_t ScopePlot::quadrantAt(const juce::Point<float> position) const noexcept
{
    const std::size_t columns = gridColumns();
    const auto cell = [](const float offset, const int length, const std::size_t cells) {
        const float share = offset / static_cast<float>(std::max(length, 1));
        const auto last = static_cast<int>(cells) - 1;
        return static_cast<std::size_t>(std::clamp(static_cast<int>(share * static_cast<float>(cells)), 0, last));
    };
    return cell(position.x, getWidth(), columns)
        + cell(position.y, getHeight(), SCOPE_QUADRANT_COUNT / columns) * columns;
}

/// Returns why the plot shows no picture, or an empty string.
/// The position histogram and the Mid/Side history need no renderer,
/// so they have no status while the renderer is unavailable.
juce::String ScopePlot::getStatusText() const
{
    return rendererUnavailable && usesRenderer() ? juce::String("Display unavailable: GPU rendering failed")
                                                 : juce::String();
}

/// Returns whether a shown display draws particles.
bool ScopePlot::usesRenderer() const
{
    return std::ranges::any_of(getPanes(), drawsParticles, &ScopePane::display);
}

/// Takes the readings of the current refresh, and paints their panes again while they move.
void ScopePlot::setReadings(const ScopeReadings newReadings, const bool moving)
{
    readings = newReadings;
    if (moving) {
        for (const auto& pane : getPanes()) {
            if (!drawsParticles(pane.display)) {
                repaint(paneArea(pane).getSmallestIntegerContainer());
            }
        }
    }
}

/// Sets the levels at the ends of the level displays.
void ScopePlot::setMeterRange(const plugin_shared::MeterRange range)
{
    if (meterRange != range) {
        meterRange = range;
        repaint();
    }
}

/// Shows a frame rate, or none, and paints it again only when its text changes.
void ScopePlot::setFramesPerSecond(const std::optional<double> rate)
{
    const auto rounded = rate.has_value() ? std::optional(juce::roundToInt(*rate)) : std::nullopt;
    if (framesPerSecond != rounded) {
        // Showing or hiding the rate also changes the labels.
        const bool labelsChange = framesPerSecond.has_value() != rounded.has_value();
        framesPerSecond = rounded;
        repaint(labelsChange ? getLocalBounds() : getFrameRateArea().getSmallestIntegerContainer());
    }
}

/// Tells the plot whether the picture of the renderer is behind the window, so the plot must be transparent.
void ScopePlot::setPictureShown(const bool shown)
{
    if (pictureShown != shown) {
        pictureShown = shown;
        repaint();
    }
}

/// Tells the plot whether the renderer cannot draw the particles.
void ScopePlot::setRendererUnavailable(const bool unavailable)
{
    if (rendererUnavailable != unavailable) {
        rendererUnavailable = unavailable;
        repaint();
    }
}

/// Tells the plot whether the output is Side alone.
void ScopePlot::setSideSoloed(const bool soloed)
{
    if (sideSoloed != soloed) {
        sideSoloed = soloed;
        repaint();
    }
}

/// Shows the displays and the look of the scope settings.
void ScopePlot::setSettings(const ScopeViewSettings& newSettings)
{
    settings = newSettings;
    repaint();
}

/// Asks to expand the quadrant under a double click, or to return to the grid.
void ScopePlot::mouseDoubleClick(const juce::MouseEvent& event)
{
    if (!event.mods.isPopupMenu()) {
        onExpansionToggled(quadrantAt(event.position));
    }
}

/// Selects the quadrant under any press in the grid, so its context menu acts on it too.
void ScopePlot::mouseDown(const juce::MouseEvent& event)
{
    const auto quadrant = quadrantAt(event.position);
    if (settings.layout == ScopeLayout::grid && quadrant != selectedQuadrant) {
        selectedQuadrant = quadrant;
        repaint();
        onSelectionChanged();
    }
}

/// Paints the guides and labels of each display, the histogram,
/// the history, the lines of the grid, and the status text.
/// The picture of the renderer has the background and the card around the rounded corners.
/// Without it the plot paints both itself.
void ScopePlot::paint(juce::Graphics& graphics)
{
    const auto plot = getLocalBounds().toFloat();
    if (pictureShown && usesRenderer()) {
        plugin_shared::openParticlePlot(graphics, getLocalBounds());
    } else {
        graphics.fillAll(juce::Colour(plugin_shared::activePalette().panel));
        graphics.setColour(juce::Colour(plugin_shared::PLOT_BACKGROUND));
        graphics.fillRoundedRectangle(plot, plugin_shared::corner_radius::PLOT);
    }
    juce::Path outline;
    outline.addRoundedRectangle(plot, plugin_shared::corner_radius::PLOT);
    const juce::Graphics::ScopedSaveState saved(graphics);
    graphics.reduceClipRegion(outline);
    const auto status = getStatusText();
    for (const auto& pane : getPanes()) {
        switch (pane.display) {
            case ScopeDisplay::lissajous:
                paintLissajousGuides(graphics, pane);
                break;
            case ScopeDisplay::polarSample:
            case ScopeDisplay::polarLevel:
                paintPolarGuides(graphics, pane);
                break;
            case ScopeDisplay::midSideHistory:
                paintHistory(graphics, paneArea(pane));
                break;
            case ScopeDisplay::positionHistogram:
                paintHistogram(graphics, paneArea(pane));
                paintPositionGuides(graphics, paneArea(pane));
                break;
        }
        graphics.setFont(plugin_shared::monoFont(LABEL_FONT_HEIGHT));
        graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, LABEL_ALPHA));
        for (const auto& [text, bounds] : getLabels(pane)) {
            graphics.drawText(text, bounds, juce::Justification::centred, false);
        }
        if (status.isNotEmpty() && drawsParticles(pane.display)) {
            graphics.setFont(plugin_shared::textFont(STATUS_FONT_HEIGHT));
            graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, STATUS_ALPHA));
            graphics.drawFittedText(status, paneArea(pane).toNearestInt(), juce::Justification::centred, STATUS_LINES);
        }
    }
    if (settings.layout == ScopeLayout::grid) {
        paintGrid(graphics);
    }
    if (framesPerSecond.has_value()) {
        plugin_shared::paintPlotReadout(graphics, juce::String(*framesPerSecond) + " FPS", getFrameRateArea());
    }
    if (sideSoloed) {
        plugin_shared::paintPlotReadout(graphics, SIDE_SOLO_TEXT, getSideSoloArea());
    }
}

/// Returns the levels of the guide lines, the multiples of LEVEL_GUIDE_DB inside the meter range.
std::vector<int> ScopePlot::guideLevels() const
{
    std::vector<int> levels;
    for (int decibels = meterRange.minDb + 1; decibels < meterRange.maxDb; ++decibels) {
        if (decibels % LEVEL_GUIDE_DB == 0) {
            levels.push_back(decibels);
        }
    }
    return levels;
}

/// Returns the number of displays in a row of the grid at the current size.
std::size_t ScopePlot::gridColumns() const noexcept
{
    const bool oneRow = static_cast<float>(getWidth()) > static_cast<float>(getHeight()) * ONE_ROW_ASPECT;
    return oneRow ? SCOPE_QUADRANT_COUNT : GRID_COLUMNS;
}

/// Returns the rectangle of a pane in pixels.
juce::Rectangle<float> ScopePlot::paneArea(const ScopePane& pane) const
{
    const auto width = static_cast<float>(getWidth());
    const auto height = static_cast<float>(getHeight());
    const auto& viewport = pane.viewport;
    return {viewport.x * width, viewport.y * height, viewport.width * width, viewport.height * height};
}

/// Paints the lines between the quadrants and a quiet outline around the selected one.
void ScopePlot::paintGrid(juce::Graphics& graphics) const
{
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, SEPARATOR_ALPHA));
    for (const auto& pane : getPanes()) {
        const auto area = paneArea(pane);
        if (pane.viewport.x > 0.0F) {
            graphics.fillRect(area.getX() - 0.5F, area.getY(), 1.0F, area.getHeight());
        }
        if (pane.viewport.y > 0.0F) {
            graphics.fillRect(area.getX(), area.getY() - 0.5F, area.getWidth(), 1.0F);
        }
    }
    const auto selected = paneArea(getPanes().at(selectedQuadrant));
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.textStrong, SELECTION_ALPHA));
    graphics.drawRoundedRectangle(
        selected.reduced(SELECTION_INSET), plugin_shared::corner_radius::PLOT, SELECTION_THICKNESS
    );
}

/// Paints the level over the stereo position as a line with a filled area below it, full left at the left edge.
/// The level colours follow the height, and the other colours the content at each position.
void ScopePlot::paintHistogram(juce::Graphics& graphics, const juce::Rectangle<float> area) const
{
    if (!readings.histogram.has_value()) {
        return;
    }
    const auto bins = readings.histogram->get().getBins();
    const auto levelY = [&](const ScopeHistogramBin& bin) {
        const float decibels
            = juce::Decibels::gainToDecibels(std::sqrt(bin.level), static_cast<float>(meterRange.minDb));
        return area.getBottom() - plugin_shared::peakMeterProportion(decibels, meterRange) * area.getHeight();
    };
    juce::Path line;
    bool visible {false};
    for (std::size_t place = 0; place < bins.size(); ++place) {
        const float share = static_cast<float>(place) / static_cast<float>(bins.size() - 1);
        const juce::Point<float> point {area.getX() + share * area.getWidth(), levelY(bins.at(place))};
        visible = visible || point.y < area.getBottom();
        if (place == 0) {
            line.startNewSubPath(point);
        } else {
            line.lineTo(point);
        }
    }
    if (!visible) {
        return;
    }
    juce::Path fill(line);
    fill.lineTo(area.getBottomRight());
    fill.lineTo(area.getBottomLeft());
    fill.closeSubPath();
    const auto gradient = settings.colours == ScopeColours::level ? levelGradient(area, meterRange)
                                                                  : contentGradient(area, bins, settings.colours);
    const juce::Graphics::ScopedSaveState saved(graphics);
    graphics.reduceClipRegion(area.getSmallestIntegerContainer());
    graphics.setGradientFill(gradient);
    graphics.setOpacity(settings.rendering == ScopeRendering::solid ? FILL_SHARE : HISTOGRAM_FILL_ALPHA);
    graphics.fillPath(fill);
    graphics.setOpacity(1.0F);
    graphics.strokePath(line, juce::PathStrokeType(TRACE_THICKNESS, juce::PathStrokeType::curved));
}

/// Paints the Mid lane above the Side lane, with the newest reading at the right edge.
void ScopePlot::paintHistory(juce::Graphics& graphics, const juce::Rectangle<float> area) const
{
    const auto [midLane, sideLane] = historyLanes(area);
    constexpr std::array laneReadings {MID_PEAK_READING, SIDE_PEAK_READING};
    const std::array laneAreas {midLane, sideLane};
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
    graphics.fillRect(area.getX(), midLane.getBottom() + LANE_GAP * 0.5F - 0.5F, area.getWidth(), 1.0F);
    for (std::size_t lane = 0; lane < laneAreas.size(); ++lane) {
        const auto& laneArea = laneAreas.at(lane);
        if (meterRange.minDb < 0 && meterRange.maxDb > 0) {
            // Full scale is the one level that every meter range is read against.
            graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
            const float fullScale = plugin_shared::peakMeterProportion(0.0F, meterRange);
            graphics.fillRect(
                laneArea.getX(), laneArea.getBottom() - fullScale * laneArea.getHeight(), laneArea.getWidth(), 1.0F
            );
        }
        paintLaneTrace(graphics, laneArea, laneReadings.at(lane));
    }
}

/// Paints the level of one lane over the history span: a trace through the peaks over their range,
/// or with Solid layers the lane filled up to the peaks.
/// A time without a reading leaves a gap.
void ScopePlot::paintLaneTrace(
    juce::Graphics& graphics,
    const juce::Rectangle<float> lane,
    const std::size_t reading
) const
{
    if (!readings.history.has_value()) {
        return;
    }
    const auto& source = readings.history->get();
    const double now = source.nowSeconds();
    const auto bins = plugin_shared::historyBins(
        source.getSeries(), now, settings.historySeconds, juce::roundToInt(lane.getWidth())
    );
    const juce::Graphics::ScopedSaveState saved(graphics);
    graphics.reduceClipRegion(lane.getSmallestIntegerContainer());
    const auto timeX = [&](const double seconds) {
        return lane.getRight() - static_cast<float>((now - seconds) / settings.historySeconds) * lane.getWidth();
    };
    const auto levelY = [&](const float decibels) {
        return lane.getBottom() - plugin_shared::peakMeterProportion(decibels, meterRange) * lane.getHeight();
    };
    std::optional<juce::Point<float>> previous;
    for (const auto& bin : bins) {
        const auto& level = bin.readings.at(reading);
        if (!level.available) {
            previous.reset();
            continue;
        }
        const auto colour = historyColour(bin, settings.colours, reading);
        const float left = timeX(bin.startSeconds);
        const float right = timeX(std::min(bin.endSeconds, now));
        const float width = std::max(1.0F, right - left);
        const float top = levelY(level.maximum);
        if (settings.rendering == ScopeRendering::solid) {
            // Opaque and one pixel wider, so the edges between two stretches show no seam at fractional positions.
            graphics.setColour(juce::Colour(plugin_shared::PLOT_BACKGROUND).interpolatedWith(colour, FILL_SHARE));
            graphics.fillRect(left, top, width + 1.0F, lane.getBottom() - top);
        } else if (level.maximum > level.minimum) {
            graphics.setColour(colour.withAlpha(ENVELOPE_ALPHA));
            graphics.fillRect(left, top, width, levelY(level.minimum) - top);
        }
        const juce::Point<float> point {(left + right) * 0.5F, top};
        graphics.setColour(colour);
        if (previous.has_value() && !bin.afterGap) {
            graphics.drawLine({*previous, point}, TRACE_THICKNESS);
        }
        previous = point;
    }
}

/// Paints the Mid and Side axes and the diagonals of the two channels.
void ScopePlot::paintLissajousGuides(juce::Graphics& graphics, const ScopePane& pane) const
{
    const auto plot = getLocalBounds().toFloat();
    const auto fit = fitScopeDisplay(pane.viewport, pane.display);
    const auto radius = static_cast<float>(fit.radius) * plot.getHeight();
    const juce::Point<float> origin {fit.originX * plot.getWidth(), fit.originY * plot.getHeight()};
    const auto square = juce::Rectangle<float>(radius * 2.0F, radius * 2.0F).withCentre(origin);
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
    graphics.drawLine({square.getTopLeft(), square.getBottomRight()}, 1.0F);
    graphics.drawLine({square.getTopRight(), square.getBottomLeft()}, 1.0F);
    graphics.drawLine({{origin.x, square.getY()}, {origin.x, square.getBottom()}}, 1.0F);
    graphics.drawLine({{square.getX(), origin.y}, {square.getRight(), origin.y}}, 1.0F);
}

/// Paints the half disc of a polar display with the lines of the two channels and Mid,
/// and for Polar level the guide levels.
void ScopePlot::paintPolarGuides(juce::Graphics& graphics, const ScopePane& pane) const
{
    const auto plot = getLocalBounds().toFloat();
    const auto fit = fitScopeDisplay(pane.viewport, pane.display);
    const auto radius = static_cast<float>(fit.radius) * plot.getHeight();
    const juce::Point<float> origin {fit.originX * plot.getWidth(), fit.originY * plot.getHeight()};
    auto disc = halfCircle(origin, radius);
    disc.closeSubPath();
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
    graphics.strokePath(disc, juce::PathStrokeType(1.0F));
    const float diagonal = radius / std::numbers::sqrt2_v<float>;
    const std::array<juce::Point<float>, 3> ends {
        juce::Point<float> {origin.x - diagonal, origin.y - diagonal},
        juce::Point<float> {origin.x, origin.y - radius},
        juce::Point<float> {origin.x + diagonal, origin.y - diagonal},
    };
    for (const auto& end : ends) {
        graphics.drawLine({origin, end}, 1.0F);
    }
    if (pane.display == ScopeDisplay::polarLevel) {
        for (const int decibels : guideLevels()) {
            const float share = plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
            graphics.strokePath(halfCircle(origin, radius * share), juce::PathStrokeType(1.0F));
        }
    }
}

/// Paints the centre and quarter lines of the position axis and the guide levels of the height.
void ScopePlot::paintPositionGuides(juce::Graphics& graphics, const juce::Rectangle<float> area) const
{
    constexpr std::array lines {0.25F, 0.5F, 0.75F};
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
    for (const float share : lines) {
        graphics.fillRect(area.getX() + share * area.getWidth(), area.getY(), 1.0F, area.getHeight());
    }
    for (const int decibels : guideLevels()) {
        const float proportion = plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
        graphics.fillRect(area.getX(), area.getBottom() - proportion * area.getHeight(), area.getWidth(), 1.0F);
    }
}
}  // namespace esgrove::ms_control
