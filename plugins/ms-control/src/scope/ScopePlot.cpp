/// Implements ScopePlot: the guides of each display, the Mid/Side history lanes, and the status text.

#include "scope/ScopePlot.h"

#include "scope/ScopeAnalysis.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeHistory.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"
#include "shared/ParameterSupport.h"
#include "shared/ui/gl/ParticleColours.h"
#include "shared/ui/HistorySeries.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/Theme.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <numbers>
#include <optional>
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
/// Size of the box a label is centred in.
constexpr float LABEL_WIDTH {32.0F};
constexpr float LABEL_HEIGHT {14.0F};
/// Distance of a label from the edge of the plot or from the guide it names.
constexpr float LABEL_INSET {4.0F};
/// Distance from a level guide to the centre of the label below it.
constexpr float LABEL_BELOW {8.0F};
/// Distance from a point of a half disc to the centre of the label outside it, along each axis.
constexpr float LABEL_OUTSIDE {10.0F};
/// Distance between the level guides, in dB.
constexpr int LEVEL_GUIDE_DB {12};
/// Smallest distance between two labelled level guides, in pixels.
constexpr float MIN_LEVEL_LABEL_DISTANCE {24.0F};
/// Gap between the two lanes of the history.
constexpr float LANE_GAP {2.0F};
/// Stroke width of the history traces.
constexpr float TRACE_THICKNESS {1.5F};
/// Opacity of the level range behind the history traces.
constexpr float ENVELOPE_ALPHA {0.28F};
/// Share of the trace colour in the filled lanes of Solid layers, over the background of the plot.
constexpr float FILL_SHARE {0.7F};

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

/// Returns the rectangle of a pane in the pixels of a plot.
juce::Rectangle<float> paneArea(const ScopeViewport& viewport, const juce::Rectangle<float> plot)
{
    return {
        plot.getX() + viewport.x * plot.getWidth(),
        plot.getY() + viewport.y * plot.getHeight(),
        viewport.width * plot.getWidth(),
        viewport.height * plot.getHeight(),
    };
}

/// Draws a label centred on a point, moved inside an area it would leave.
void drawLabel(
    juce::Graphics& graphics,
    const juce::String& text,
    const juce::Point<float> centre,
    const juce::Rectangle<float> area
)
{
    const auto box = juce::Rectangle<float>(LABEL_WIDTH, LABEL_HEIGHT)
                         .withCentre(centre)
                         .constrainedWithin(area.reduced(LABEL_INSET));
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, LABEL_ALPHA));
    graphics.drawText(text, box, juce::Justification::centred, false);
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
}  // namespace

/// Creates an empty plot, which leaves presses to the scope around it.
ScopePlot::ScopePlot()
{
    setComponentID("scope-plot");
    setAccessible(false);
}

/// Returns the shown displays with their place in the plot at its current size.
std::vector<ScopePane> ScopePlot::getPanes() const
{
    const float aspect
        = getLocalBounds().isEmpty() ? 1.0F : static_cast<float>(getWidth()) / static_cast<float>(getHeight());
    return {{.display = settings.display, .viewport = {.plotAspect = aspect}}};
}

/// Returns why the plot shows no picture, or an empty string.
/// The Mid/Side history needs no OpenGL, so it has no status while the renderer is unavailable.
juce::String ScopePlot::getStatusText() const
{
    return rendererUnavailable && usesRenderer() ? juce::String("Display unavailable: needs OpenGL 3.3")
                                                 : juce::String();
}

/// Returns whether a shown display draws particles.
bool ScopePlot::usesRenderer() const
{
    return !std::ranges::all_of(getPanes(), [](const ScopePane& pane) {
        return pane.display == ScopeDisplay::midSideHistory;
    });
}

/// Takes the history of the current refresh, and paints it again while it moves.
void ScopePlot::setHistory(const plugin_shared::OptionalRef<const ScopeHistory> newHistory, const bool moving)
{
    history = newHistory;
    if (moving && std::ranges::contains(getPanes(), ScopeDisplay::midSideHistory, &ScopePane::display)) {
        repaint();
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

/// Tells the plot whether OpenGL can draw the particles.
void ScopePlot::setRendererUnavailable(const bool unavailable)
{
    if (rendererUnavailable != unavailable) {
        rendererUnavailable = unavailable;
        repaint();
    }
}

/// Shows the displays and the look of the scope settings.
void ScopePlot::setSettings(const ScopeViewSettings& newSettings)
{
    settings = newSettings;
    repaint();
}

/// Paints the guides of each display, the history, and the status text.
/// Without the renderer it also paints the background, with the card around the rounded corners.
void ScopePlot::paint(juce::Graphics& graphics)
{
    const auto plot = getLocalBounds().toFloat();
    if (rendererUnavailable || !usesRenderer()) {
        graphics.fillAll(juce::Colour(plugin_shared::activePalette().panel));
        graphics.setColour(juce::Colour(plugin_shared::PLOT_BACKGROUND));
        graphics.fillRoundedRectangle(plot, plugin_shared::corner_radius::PLOT);
    }
    juce::Path outline;
    outline.addRoundedRectangle(plot, plugin_shared::corner_radius::PLOT);
    const juce::Graphics::ScopedSaveState saved(graphics);
    graphics.reduceClipRegion(outline);
    graphics.setFont(plugin_shared::monoFont(LABEL_FONT_HEIGHT));
    for (const auto& pane : getPanes()) {
        const auto area = paneArea(pane.viewport, plot);
        switch (pane.display) {
            case ScopeDisplay::lissajous:
                paintLissajousGuides(graphics, pane);
                break;
            case ScopeDisplay::polarSample:
            case ScopeDisplay::polarLevel:
                paintPolarGuides(graphics, pane);
                break;
            case ScopeDisplay::midSideHistory:
                paintHistory(graphics, area);
                break;
            case ScopeDisplay::positionHistogram:
                paintPositionGuides(graphics, area);
                break;
        }
    }
    if (const auto status = getStatusText(); status.isNotEmpty()) {
        graphics.setFont(plugin_shared::textFont(STATUS_FONT_HEIGHT));
        graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, STATUS_ALPHA));
        graphics.drawFittedText(status, getLocalBounds(), juce::Justification::centred, 2);
    }
}

/// Paints the Mid lane above the Side lane, with the newest reading at the right edge.
void ScopePlot::paintHistory(juce::Graphics& graphics, const juce::Rectangle<float> area) const
{
    auto lanes = area;
    const auto midLane = lanes.removeFromTop((area.getHeight() - LANE_GAP) * 0.5F);
    const auto sideLane = lanes.withTrimmedTop(LANE_GAP);
    constexpr std::array readings {MID_PEAK_READING, SIDE_PEAK_READING};
    constexpr std::array names {"Mid", "Side"};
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
        paintLaneTrace(graphics, laneArea, readings.at(lane));
        drawLabel(graphics, names.at(lane), laneArea.getTopLeft(), laneArea);
    }
    drawLabel(
        graphics, juce::String(juce::roundToInt(settings.historySeconds)) + " s", sideLane.getBottomRight(), sideLane
    );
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
    if (!history.has_value()) {
        return;
    }
    const auto& source = history->get();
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

/// Paints a half circle for every guide level inside the range, with its level where there is room for the label.
void ScopePlot::paintLevelRings(juce::Graphics& graphics, const juce::Point<float> origin, const float radius) const
{
    const float guideDistance
        = radius * static_cast<float>(LEVEL_GUIDE_DB) / static_cast<float>(meterRange.maxDb - meterRange.minDb);
    const int labelStep = guideDistance >= MIN_LEVEL_LABEL_DISTANCE ? LEVEL_GUIDE_DB : LEVEL_GUIDE_DB * 2;
    const int first = juce::roundToInt(std::ceil(static_cast<float>(meterRange.minDb + 1) / LEVEL_GUIDE_DB));
    for (int decibels = first * LEVEL_GUIDE_DB; decibels < meterRange.maxDb; decibels += LEVEL_GUIDE_DB) {
        const float ring = radius * plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
        juce::Path arc;
        arc.addCentredArc(
            origin.x,
            origin.y,
            ring,
            ring,
            0.0F,
            -juce::MathConstants<float>::halfPi,
            juce::MathConstants<float>::halfPi,
            true
        );
        graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
        graphics.strokePath(arc, juce::PathStrokeType(1.0F));
        if (decibels % labelStep == 0) {
            const auto label = juce::Rectangle<float>(LABEL_WIDTH, LABEL_HEIGHT)
                                   .withPosition(origin.x + LABEL_INSET, origin.y - ring);
            graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, LABEL_ALPHA));
            graphics.drawText(juce::String(decibels), label, juce::Justification::centredLeft, false);
        }
    }
}

/// Paints the Mid and Side axes and the diagonals of the two channels, with their names.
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
    // The labels stand beside their lines.
    const float beside = LABEL_HEIGHT;
    drawLabel(graphics, "L", square.getTopLeft().translated(beside * 2.0F, 0.0F), square);
    drawLabel(graphics, "R", square.getTopRight().translated(-beside * 2.0F, 0.0F), square);
    drawLabel(graphics, "M", {origin.x + beside, square.getY()}, square);
    drawLabel(graphics, "S", {square.getRight(), origin.y - beside}, square);
}

/// Paints the half disc of a polar display with the lines of the two channels and Mid,
/// and for Polar level the guide levels.
void ScopePlot::paintPolarGuides(juce::Graphics& graphics, const ScopePane& pane) const
{
    const auto plot = getLocalBounds().toFloat();
    const auto area = paneArea(pane.viewport, plot);
    const auto fit = fitScopeDisplay(pane.viewport, pane.display);
    const auto radius = static_cast<float>(fit.radius) * plot.getHeight();
    const juce::Point<float> origin {fit.originX * plot.getWidth(), fit.originY * plot.getHeight()};
    juce::Path disc;
    disc.addCentredArc(
        origin.x,
        origin.y,
        radius,
        radius,
        0.0F,
        -juce::MathConstants<float>::halfPi,
        juce::MathConstants<float>::halfPi,
        true
    );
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
        paintLevelRings(graphics, origin, radius);
    }
    // The labels stand outside the half disc at the end of their lines.
    drawLabel(graphics, "L", {origin.x - diagonal - LABEL_OUTSIDE, origin.y - diagonal - LABEL_OUTSIDE}, area);
    drawLabel(graphics, "M", {origin.x, origin.y - radius - LABEL_OUTSIDE}, area);
    drawLabel(graphics, "R", {origin.x + diagonal + LABEL_OUTSIDE, origin.y - diagonal - LABEL_OUTSIDE}, area);
    drawLabel(graphics, "S", {origin.x - radius + LABEL_OUTSIDE, origin.y + LABEL_OUTSIDE}, area);
    drawLabel(graphics, "S", {origin.x + radius - LABEL_OUTSIDE, origin.y + LABEL_OUTSIDE}, area);
}

/// Paints the centre and quarter lines of the position axis with the names of its ends,
/// and the guide levels of the height.
void ScopePlot::paintPositionGuides(juce::Graphics& graphics, const juce::Rectangle<float> area) const
{
    constexpr std::array lines {0.25F, 0.5F, 0.75F};
    graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
    for (const float share : lines) {
        graphics.fillRect(area.getX() + share * area.getWidth(), area.getY(), 1.0F, area.getHeight());
    }
    const float guideDistance = area.getHeight() * static_cast<float>(LEVEL_GUIDE_DB)
        / static_cast<float>(meterRange.maxDb - meterRange.minDb);
    const int labelStep = guideDistance >= MIN_LEVEL_LABEL_DISTANCE ? LEVEL_GUIDE_DB : LEVEL_GUIDE_DB * 2;
    const int first = juce::roundToInt(std::ceil(static_cast<float>(meterRange.minDb + 1) / LEVEL_GUIDE_DB));
    for (int decibels = first * LEVEL_GUIDE_DB; decibels < meterRange.maxDb; decibels += LEVEL_GUIDE_DB) {
        const float proportion = plugin_shared::peakMeterProportion(static_cast<float>(decibels), meterRange);
        const float y = area.getBottom() - proportion * area.getHeight();
        graphics.setColour(plotColour(plugin_shared::PLOT_PALETTE.text, GUIDE_ALPHA));
        graphics.fillRect(area.getX(), y, area.getWidth(), 1.0F);
        // The names of the axis stand in the bottom row.
        if (decibels % labelStep == 0 && y < area.getBottom() - LABEL_HEIGHT * 2.0F) {
            drawLabel(graphics, juce::String(decibels), {area.getX(), y + LABEL_BELOW}, area);
        }
    }
    drawLabel(graphics, "L", area.getBottomLeft(), area);
    drawLabel(graphics, "C", {area.getCentreX(), area.getBottom()}, area);
    drawLabel(graphics, "R", area.getBottomRight(), area);
}
}  // namespace esgrove::ms_control
