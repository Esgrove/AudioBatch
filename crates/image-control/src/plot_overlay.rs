//! GPU-rendered plot guides, response overlays, and retained gestures over the persistent spectrogram shader.

use std::cell::RefCell;
use std::time::Instant;

use iced::advanced::text::Paragraph as _;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use image_control_dsp::{BandResponseKey, FrequencyScale, PhaseSelection};
use plugin_shared_ui::drawing::{draw_readout, readout_bounds};

pub(super) use responses::PlotRenderer;

use super::plot_layout::PlotLayout;
use super::theme;
use crate::params::{Snapshot, band_parameter_id, parameter_spec};

#[path = "plot_input.rs"]
mod input;
#[path = "plot_responses.rs"]
mod responses;
#[cfg(test)]
#[path = "plot_overlay_tests.rs"]
mod tests;
use input::Interaction;

#[cfg(test)]
#[path = "plot_widget_tests.rs"]
mod widget_tests;

/// Bounds shared by the grid, hit testing, and DSP crossover controls. The axis itself starts lower.
const MIN_FREQUENCY: f64 = 20.0;
const MAX_FREQUENCY: f64 = 20_000.0;
const GRAB_DISTANCE: f32 = 6.0;
const LABEL_GAP: f32 = 4.0;
const PILL_BOTTOM_INSET: f32 = 7.5;
const GRID_ALPHA: f32 = 0.04;
/// Opacity of the frequency and position labels of the axes.
const AXIS_LABEL_ALPHA: f32 = 0.55;
const CENTER_GRID_ALPHA: f32 = 0.1;
const LOG_GRID_FREQUENCIES: [f64; 12] = [
    20.0, 30.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 16_000.0, 20_000.0,
];
const MEL_GRID_FREQUENCIES: [f64; 16] = [
    20.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 3000.0, 4000.0, 6000.0, 8000.0, 10_000.0, 12_000.0, 14_000.0, 16_000.0,
    18_000.0, 20_000.0,
];

/// A foreground guide widget has no image data and leaves analysis entirely in the shader beneath it.
pub(super) struct PlotOverlay<Message> {
    crossovers: [f64; 3],
    widths: [f64; 4],
    soloed: [bool; 4],
    scale: FrequencyScale,
    sample_rate: f32,
    phase: PhaseSelection,
    epoch: u64,
    enabled: bool,
    layout: PlotLayout,
    position_curve: Option<(f64, f64)>,
    frame_rate: Option<f32>,
    on_event: fn(PlotEvent) -> Message,
}

/// Geometry caches and interaction ownership survive ordinary view rebuilding.
struct PlotState<Renderer: responses::PlotRenderer = iced::Renderer> {
    layout: PlotLayout,
    input: Interaction,
    responses: RefCell<responses::ResponseCache<Renderer>>,
    position_curve: RefCell<responses::PositionOverlay<Renderer>>,
}

/// Centered renderer text and its matching anchor in plot coordinates.
struct LabelPlacement {
    text: text::Text,
    anchor: Point,
}

/// Plain-unit editor commands. Every `Begin`/`BeginBand`/`BeginGain` is balanced by `End`.
/// `Change` and `ChangeBand` carry plain Hz targets. `BeginGain`/`ChangeGain`'s bool is true for Mid, false for Side.
/// `ChangeGain` is an absolute dB delta from the values captured by `BeginGain`, not an incremental write.
/// The editor captures Link and gain baselines at `BeginGain`, clamps gains, and closes those exact host ids at `End`.
/// `Reset` is one self-contained default-frequency transaction. `HoverBand` never opens a parameter edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlotEvent {
    Begin(usize),
    Change(usize, f64),
    BeginBand(usize),
    ChangeBand([f64; 3]),
    BeginGain(usize, bool),
    ChangeGain(usize, bool, f64),
    Reset(usize),
    HoverBand(Option<usize>),
    End,
}

impl<Message> PlotOverlay<Message> {
    /// Uses ordered authoritative plain-Hz crossover readback for every new view.
    pub(super) fn new(crossovers: [f64; 3], on_event: fn(PlotEvent) -> Message) -> Self {
        Self {
            crossovers,
            widths: [1.0; 4],
            soloed: [false; 4],
            scale: FrequencyScale::Logarithmic,
            sample_rate: 48_000.0,
            phase: PhaseSelection::default(),
            epoch: 0,
            enabled: true,
            layout: PlotLayout::default(),
            position_curve: None,
            frame_rate: None,
            on_event,
        }
    }

    /// Expands the plot and moves axes inside it without changing gesture coordinates independently.
    pub(super) const fn layout(mut self, layout: PlotLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Shapes the band curves for the sample rate in hertz and the phase that the processor uses.
    pub(super) const fn band_responses(mut self, sample_rate: f32, phase: PhaseSelection) -> Self {
        self.sample_rate = sample_rate;
        self.phase = phase;
        self
    }

    /// Projects every guide and gesture on the particle axis and reads independent Width and Solo targets.
    /// Snapshot crossovers are normalized and are deliberately not used in place of new's plain-Hz readback.
    pub(super) fn display(mut self, mel_scale: bool, snapshot: &Snapshot) -> Self {
        self.scale = frequency_scale(mel_scale);
        self.widths = std::array::from_fn(|band| {
            band_parameter_id(band, 2)
                .and_then(parameter_spec)
                .zip(snapshot.bands.get(band))
                .map_or(1.0, |(spec, controls)| spec.normalized_to_plain(controls.width))
        });
        self.soloed = snapshot.bands.map(|band| band.solo >= 0.5);
        self
    }

    /// Invalidates captured origins after restore, comparison, undo/redo, or another forced interaction cancel.
    /// The owner must close its outstanding host gesture immediately when advancing this token.
    /// The next widget event emits End for any retained old drag, with no stale Change before it.
    pub(super) const fn interaction_epoch(mut self, epoch: u64) -> Self {
        self.epoch = epoch;
        self
    }

    /// Rejects input while preserving display, and cancels a captured drag on the next widget event.
    pub(super) const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Shows the stereo mapping for 2.5 seconds after a validated setting changes, then fades for 0.5 seconds.
    /// Initial construction seeds the settings without displaying an unsolicited overlay.
    pub(super) fn position_curve(mut self, midpoint_db: f64, edge_db: f64) -> Self {
        self.position_curve = responses::valid_position_curve(midpoint_db, edge_db).then_some((midpoint_db, edge_db));
        self
    }

    /// Shows the refresh rate in frames per second below the row of the band names.
    pub(super) const fn frame_rate(mut self, frames_per_second: Option<f32>) -> Self {
        self.frame_rate = frames_per_second;
        self
    }

    /// Draws the lines of the stereo positions, with letters at the channels and the centre where there is room.
    fn draw_position_axis(
        &self,
        renderer: &mut impl text::Renderer<Font = iced::Font>,
        bounds: Rectangle,
        outer: Rectangle,
        label_color: Color,
        occupied: &mut Vec<Rectangle>,
        viewport: &Rectangle,
    ) {
        for (share, label) in [(0.0, "L"), (0.25, ""), (0.5, "C"), (0.75, ""), (1.0, "R")] {
            let y = f32::mul_add(share, bounds.height, bounds.y);
            line(
                renderer,
                Rectangle::new(Point::new(bounds.x, y), Size::new(bounds.width, 1.0)),
                bounds,
                theme::PLOT
                    .text
                    .scale_alpha(if label == "C" { CENTER_GRID_ALPHA } else { GRID_ALPHA }),
            );
            let label_bounds = if self.layout.maximized {
                maximized_position_label_bounds(y, bounds, label_size(label))
            } else {
                position_label_bounds(y, bounds, outer, label_size(label))
            };
            if !label.is_empty()
                && let Some(label_bounds) = label_bounds.filter(|candidate| !overlaps_labels(*candidate, occupied))
            {
                if self.layout.maximized {
                    axis_pill(renderer, label_bounds);
                }
                label_at(renderer, label.into(), label_bounds, label_color, viewport);
                occupied.push(label_bounds);
            }
        }
    }

    /// Draws measured band names and independent Width readouts without colliding with existing axis labels.
    fn draw_band_labels(
        &self,
        renderer: &mut impl text::Renderer<Font = iced::Font>,
        bounds: Rectangle,
        hovered: Option<usize>,
        frame_rate: Option<Rectangle>,
        occupied: &mut Vec<Rectangle>,
        viewport: &Rectangle,
    ) {
        let mut left = bounds.x;
        for (band, name) in super::layout::BAND_NAMES.into_iter().enumerate() {
            let right = self.crossovers.get(band).map_or(bounds.x + bounds.width, |frequency| {
                frequency_x(*frequency, bounds, self.scale)
            });
            if let Some(label_bounds) = band_label_bounds(left, right, bounds, label_size(name))
                .filter(|candidate| !overlaps_labels(*candidate, occupied))
            {
                label_at(
                    renderer,
                    name.into(),
                    label_bounds,
                    theme::PLOT.text.scale_alpha(0.7),
                    viewport,
                );
                occupied.push(label_bounds);
                if hovered == Some(band) {
                    let label = format!("Width {:.2}", self.widths.get(band).copied().unwrap_or(1.0));
                    if let Some(pill) =
                        width_label_bounds(left, right, label_bounds, bounds, label_size(&label), frame_rate)
                            .filter(|candidate| !overlaps_labels(*candidate, occupied))
                    {
                        crossover_label(renderer, label, pill, true, viewport);
                        occupied.push(pill);
                    }
                }
            }
            left = right;
        }
    }

    /// Draws markers and their collision-aware pills, prioritizing the captured marker's annotation.
    fn draw_crossovers(
        &self,
        renderer: &mut impl text::Renderer<Font = iced::Font>,
        bounds: Rectangle,
        hovered: Option<usize>,
        interaction: &Interaction,
        occupied: &mut Vec<Rectangle>,
        viewport: &Rectangle,
    ) {
        for (index, frequency) in self.crossovers.into_iter().enumerate() {
            let active = hovered == Some(index) || interaction.band_edge_active(index, self.epoch);
            let x = frequency_x(frequency, bounds, self.scale);
            if active {
                for layer in 1..=4 {
                    let share = layer as f32 * 0.25;
                    let thickness = 16.0 * share;
                    line(
                        renderer,
                        Rectangle::new(
                            Point::new(thickness.mul_add(-0.5, x), bounds.y),
                            Size::new(thickness, bounds.height),
                        ),
                        bounds,
                        theme::PLOT.caution.scale_alpha(0.3 * (1.0 - share)),
                    );
                }
            }
            line(
                renderer,
                Rectangle::new(
                    Point::new(x, bounds.y),
                    Size::new(if active { 2.2 } else { 1.0 }, bounds.height),
                ),
                bounds,
                theme::PLOT.caution.scale_alpha(if active { 0.9 } else { 0.4 }),
            );
        }
        let mut indices = [0, 1, 2];
        indices.sort_by_key(|index| hovered != Some(*index));
        for index in indices {
            let Some(frequency) = self.crossovers.get(index).copied() else {
                continue;
            };
            let label = plugin_shared_ui::controls::format_frequency(frequency);
            if let Some(pill) = crossover_label_bounds(
                frequency_x(frequency, bounds, self.scale),
                bounds,
                label_size(&label),
                occupied,
            ) {
                crossover_label(renderer, label, pill, hovered == Some(index), viewport);
                occupied.push(pill);
            }
        }
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for PlotOverlay<Message>
where
    Renderer: responses::PlotRenderer + 'static,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<PlotState<Renderer>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(PlotState::<Renderer> {
            layout: self.layout,
            ..PlotState::default()
        })
    }

    /// Discards pointer origins when switching axis gutters after the editor closes the host gesture.
    fn diff(&self, tree: &mut tree::Tree) {
        let state = tree.state.downcast_mut::<PlotState<Renderer>>();
        if state.layout != self.layout {
            state.layout = self.layout;
            state.input = Interaction::default();
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fill, Size::ZERO))
    }

    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<PlotState<Renderer>>();
        let bounds = self.layout.plot(layout.bounds());
        let result = state.input.update(
            event,
            cursor,
            bounds,
            self.crossovers,
            self.scale,
            self.epoch,
            self.enabled,
        );
        if result.capture {
            shell.capture_event();
        }
        if result.redraw {
            shell.request_redraw();
        }
        for event in result.events {
            shell.publish((self.on_event)(event));
        }
        let hover_cursor = match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => mouse::Cursor::Available(*position),
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(iced::window::Event::Unfocused) => {
                mouse::Cursor::Unavailable
            }
            _ => cursor,
        };
        let hovered = self
            .enabled
            .then(|| {
                state
                    .input
                    .hover(hover_cursor, bounds, self.crossovers, self.scale, self.epoch)
                    .band
            })
            .flatten();
        let mut responses = state.responses.borrow_mut();
        let animating = if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            responses.advance_hover(hovered, *now)
        } else {
            responses.observe_hover(hovered, Instant::now())
        };
        if animating {
            shell.request_redraw();
        }
        if state
            .position_curve
            .borrow_mut()
            .observe(self.position_curve, Instant::now())
        {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if !self.enabled {
            return mouse::Interaction::None;
        }
        tree.state.downcast_ref::<PlotState<Renderer>>().input.cursor(
            cursor,
            self.layout.plot(layout.bounds()),
            self.crossovers,
            self.scale,
            self.epoch,
        )
    }

    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let outer = layout.bounds();
        let bounds = self.layout.plot(outer);
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let state = tree.state.downcast_ref::<PlotState<Renderer>>();
        let hovered = if self.enabled {
            state
                .input
                .hover(cursor, bounds, self.crossovers, self.scale, self.epoch)
        } else {
            input::HoverTarget::default()
        };
        responses::draw_bands(
            renderer,
            &state.responses,
            bounds,
            self.crossovers,
            BandResponseKey::new(
                self.sample_rate,
                self.phase,
                self.crossovers.map(|frequency| frequency as f32),
            ),
            self.scale,
            self.soloed,
        );
        for &frequency in grid_line_frequencies(self.scale) {
            line(
                renderer,
                Rectangle::new(
                    Point::new(frequency_x(frequency, bounds, self.scale), bounds.y),
                    Size::new(1.0, bounds.height),
                ),
                bounds,
                theme::PLOT.text.scale_alpha(GRID_ALPHA),
            );
        }
        // Labels beside the plot sit on the panel, which follows the theme. Only the plot is dark in every theme.
        let label_color = if self.layout.maximized {
            theme::PLOT.text
        } else {
            theme::palette(theme).text
        }
        .scale_alpha(AXIS_LABEL_ALPHA);
        let frequency_labels = if self.layout.maximized {
            maximized_frequency_labels(bounds, self.scale)
        } else {
            frequency_labels(bounds, outer, self.scale)
        };
        let mut occupied = frequency_labels.iter().map(|(_, bounds)| *bounds).collect::<Vec<_>>();
        for (label, label_bounds) in frequency_labels {
            if self.layout.maximized {
                axis_pill(renderer, label_bounds);
            }
            label_at(renderer, label, label_bounds, label_color, viewport);
        }
        self.draw_position_axis(renderer, bounds, outer, label_color, &mut occupied, viewport);
        let frame_rate = self
            .frame_rate
            .map(|rate| (format!("{rate:.0} FPS"), frame_rate_area(bounds)));
        let frame_rate_bounds = frame_rate.as_ref().map(|(label, area)| readout_bounds(label, *area));
        occupied.extend(frame_rate_bounds);
        self.draw_band_labels(
            renderer,
            bounds,
            hovered.band,
            frame_rate_bounds,
            &mut occupied,
            viewport,
        );
        if let Some((label, area)) = frame_rate {
            draw_readout(renderer, label, area, viewport);
        }
        self.draw_crossovers(renderer, bounds, hovered.marker, &state.input, &mut occupied, viewport);
        responses::draw_position_curve(
            renderer,
            &state.position_curve,
            self.position_curve,
            bounds,
            viewport,
            Instant::now(),
        );
    }
}

impl<Renderer: responses::PlotRenderer> Default for PlotState<Renderer> {
    fn default() -> Self {
        Self {
            layout: PlotLayout::default(),
            input: Interaction::default(),
            responses: RefCell::default(),
            position_curve: RefCell::default(),
        }
    }
}

impl<'a, Message: 'a, Renderer> From<PlotOverlay<Message>> for Element<'a, Message, Theme, Renderer>
where
    Renderer: responses::PlotRenderer + 'static,
{
    fn from(overlay: PlotOverlay<Message>) -> Self {
        Self::new(overlay)
    }
}

/// Returns the crossover line at a position, or else the band there, inside the plot of an overlay with these bounds.
pub(super) fn target_at(
    position: Point,
    bounds: Rectangle,
    layout: PlotLayout,
    crossovers: [f64; 3],
    mel_scale: bool,
) -> input::HoverTarget {
    let plot = layout.plot(bounds);
    input::HoverTarget::at(position, plot, crossovers, frequency_scale(mel_scale))
}

/// Returns the frequency axis for the display preference.
pub(super) const fn frequency_scale(mel_scale: bool) -> FrequencyScale {
    if mel_scale {
        FrequencyScale::Mel
    } else {
        FrequencyScale::Logarithmic
    }
}

/// Measures the same embedded face and line height used to draw every plot annotation.
pub(super) fn label_size(label: &str) -> Size {
    let paragraph = <iced::Renderer as text::Renderer>::Paragraph::with_text(label_text(
        label,
        Size::new(f32::INFINITY, theme::ANNOTATION_SIZE),
    ));
    Size::new(paragraph.min_width().ceil(), paragraph.min_height().ceil())
}

/// Places L/C/R inside the expanded plot, away from the frequency pills.
pub(super) fn maximized_position_label_bounds(y: f32, plot: Rectangle, size: Size) -> Option<Rectangle> {
    let area = Rectangle::new(
        Point::new(plot.x + LABEL_GAP, plot.y + LABEL_GAP),
        Size::new(20.0_f32.min((plot.width - 8.0).max(0.0)), (plot.height - 8.0).max(0.0)),
    );
    contained_label(
        Point::new(area.center_x(), y),
        Size::new(size.width + 8.0, size.height + 4.0),
        area,
    )
}

/// Emits only a contained geometric quad into Iced's renderer, never a CPU-generated pixel buffer.
pub(super) fn line(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle, plot: Rectangle, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: guide_bounds(bounds, plot),
            ..renderer::Quad::default()
        },
        color,
    );
}

/// Draws center-aligned text from its rectangle's center, as required by Iced's renderer anchor contract.
pub(super) fn label_at(
    renderer: &mut impl text::Renderer<Font = iced::Font>,
    content: String,
    bounds: Rectangle,
    color: Color,
    viewport: &Rectangle,
) {
    let placement = label_placement(content, bounds);
    renderer.fill_text(placement.text, placement.anchor, color, *viewport);
}

/// Uses the reference tick density for each horizontal projection.
const fn grid_frequencies(scale: FrequencyScale) -> &'static [f64] {
    match scale {
        FrequencyScale::Logarithmic => &LOG_GRID_FREQUENCIES,
        FrequencyScale::Mel => &MEL_GRID_FREQUENCIES,
    }
}

/// Returns the frequencies with a grid line.
/// The last label stands at the end of the axis, where the edge of the plot is the line.
fn grid_line_frequencies(scale: FrequencyScale) -> &'static [f64] {
    let frequencies = grid_frequencies(scale);
    frequencies.split_last().map_or(frequencies, |(_, inner)| inner)
}

/// Returns the same inner bounds used to inset the GPU shader behind these guides.
#[cfg(test)]
fn plot_bounds(bounds: Rectangle) -> Rectangle {
    PlotLayout::default().plot(bounds)
}

/// Projects frequency without conflating the host's skewed normalized value with logarithmic screen position.
fn frequency_x(frequency: f64, bounds: Rectangle, scale: FrequencyScale) -> f32 {
    (scale.normalized(frequency.clamp(MIN_FREQUENCY, MAX_FREQUENCY)) as f32).mul_add(bounds.width, bounds.x)
}

/// Clamps out-of-bounds pointer motion so a captured marker remains editable outside the plot.
fn x_frequency(x: f32, bounds: Rectangle, scale: FrequencyScale) -> f64 {
    let share = f64::from(((x - bounds.x) / bounds.width.max(f32::EPSILON)).clamp(0.0, 1.0));
    scale.frequency(share).clamp(MIN_FREQUENCY, MAX_FREQUENCY)
}

/// Chooses the nearest marker, with the later marker winning exact ties like the reference view.
fn hit_test(cursor: mouse::Cursor, bounds: Rectangle, crossovers: [f64; 3], scale: FrequencyScale) -> Option<usize> {
    let position = cursor.position().filter(|point| bounds.contains(*point))?;
    let mut nearest = None;
    let mut distance = GRAB_DISTANCE;
    for (index, frequency) in crossovers.into_iter().enumerate() {
        let candidate = (position.x - frequency_x(frequency, bounds, scale)).abs();
        if candidate <= distance {
            nearest = Some(index);
            distance = candidate;
        }
    }
    nearest
}

/// Shares annotation shaping and alignment between measured geometry and the production GPU text call.
fn label_text<Content>(content: Content, bounds: Size) -> text::Text<Content> {
    text::Text {
        content,
        bounds,
        size: theme::ANNOTATION_SIZE.into(),
        line_height: text::LineHeight::Relative(1.0),
        font: theme::TEXT,
        align_x: text::Alignment::Center,
        align_y: iced::alignment::Vertical::Center,
        shaping: text::Shaping::Basic,
        wrapping: text::Wrapping::None,
    }
}

/// Keeps a complete annotation in its available area without squeezing or clipping its glyphs.
fn contained_label(center: Point, size: Size, area: Rectangle) -> Option<Rectangle> {
    if size.width <= 0.0 || size.height <= 0.0 || size.width > area.width || size.height > area.height {
        return None;
    }
    Some(Rectangle::new(
        Point::new(
            size.width
                .mul_add(-0.5, center.x)
                .clamp(area.x, area.x + area.width - size.width),
            size.height
                .mul_add(-0.5, center.y)
                .clamp(area.y, area.y + area.height - size.height),
        ),
        size,
    ))
}

/// Centers each band name between its markers, hiding names that cannot fit with a clear side inset.
fn band_label_bounds(left: f32, right: f32, plot: Rectangle, size: Size) -> Option<Rectangle> {
    let area = Rectangle::new(
        Point::new(left + LABEL_GAP, plot.y + LABEL_GAP),
        Size::new(
            LABEL_GAP.mul_add(-2.0, right - left).max(0.0),
            LABEL_GAP.mul_add(-2.0, plot.height).max(0.0),
        ),
    );
    contained_label(
        Point::new(left.midpoint(right), size.height.mul_add(0.5, area.y)),
        size,
        area,
    )
}

/// Returns the row of the frame rate, below the band names and as wide as the plot.
fn frame_rate_area(plot: Rectangle) -> Rectangle {
    let name_height = label_size(super::layout::BAND_NAMES[0]).height;
    Rectangle::new(
        Point::new(plot.x + LABEL_GAP, LABEL_GAP.mul_add(2.0, plot.y + name_height)),
        Size::new(LABEL_GAP.mul_add(-2.0, plot.width).max(0.0), name_height + LABEL_GAP),
    )
}

/// Positions the complete width pill beneath its band name, or beneath the frame rate where the two would meet,
/// hiding it when the band cannot contain it.
fn width_label_bounds(
    left: f32,
    right: f32,
    name: Rectangle,
    plot: Rectangle,
    size: Size,
    frame_rate: Option<Rectangle>,
) -> Option<Rectangle> {
    let below_name = label_bounds_below(left, right, name, plot, size)?;
    match frame_rate {
        Some(rate) if overlaps_labels(below_name, &[rate]) => label_bounds_below(left, right, rate, plot, size),
        _ => Some(below_name),
    }
}

/// Centers a pill in a band beneath another label.
fn label_bounds_below(left: f32, right: f32, name: Rectangle, plot: Rectangle, size: Size) -> Option<Rectangle> {
    let area = Rectangle::new(
        Point::new(left + LABEL_GAP, name.y + name.height + LABEL_GAP),
        Size::new(
            LABEL_GAP.mul_add(-2.0, right - left).max(0.0),
            (plot.y + plot.height - name.y - name.height - LABEL_GAP).max(0.0),
        ),
    );
    contained_label(
        Point::new(left.midpoint(right), size.height.mul_add(0.5, area.y) + LABEL_GAP),
        Size::new(LABEL_GAP.mul_add(2.0, size.width), size.height + LABEL_GAP),
        area,
    )
}

/// Keeps the lowest and highest analyzed frequencies readable
/// before admitting non-overlapping interior ticks on compressed axes.
fn frequency_labels(plot: Rectangle, outer: Rectangle, scale: FrequencyScale) -> Vec<(String, Rectangle)> {
    let mut labels = Vec::new();
    let mut occupied = Vec::new();
    let endpoints = [MIN_FREQUENCY, MAX_FREQUENCY];
    for frequency in endpoints.into_iter().chain(
        grid_frequencies(scale)
            .iter()
            .copied()
            .filter(|frequency| *frequency > MIN_FREQUENCY && *frequency < MAX_FREQUENCY),
    ) {
        let label = if frequency >= 1000.0 {
            format!("{:.0}k", frequency * 0.001)
        } else {
            format!("{frequency:.0}")
        };
        if let Some(bounds) = frequency_label_bounds(frequency, plot, outer, label_size(&label), scale)
            .filter(|candidate| !overlaps_labels(*candidate, &occupied))
        {
            occupied.push(bounds);
            labels.push((label, bounds));
        }
    }
    labels
}

/// Reserves the position-axis column while fitting endpoint-first tick pills inside an expanded plot.
fn maximized_frequency_labels(plot: Rectangle, scale: FrequencyScale) -> Vec<(String, Rectangle)> {
    let area = Rectangle::new(
        Point::new(plot.x + 28.0, plot.y + plot.height - 22.0),
        Size::new((plot.width - 32.0).max(0.0), 18.0),
    );
    let mut labels = Vec::new();
    let mut occupied = Vec::new();
    for frequency in [MIN_FREQUENCY, MAX_FREQUENCY].into_iter().chain(
        grid_frequencies(scale)
            .iter()
            .copied()
            .filter(|frequency| *frequency > MIN_FREQUENCY && *frequency < MAX_FREQUENCY),
    ) {
        let label = if frequency >= 1000.0 {
            format!("{:.0}k", frequency * 0.001)
        } else {
            format!("{frequency:.0}")
        };
        let text = label_size(&label);
        if let Some(bounds) = contained_label(
            Point::new(frequency_x(frequency, plot, scale), area.center_y()),
            Size::new(text.width + 8.0, text.height + 4.0),
            area,
        )
        .filter(|candidate| !overlaps_labels(*candidate, &occupied))
        {
            occupied.push(bounds);
            labels.push((label, bounds));
        }
    }
    labels
}

/// Provides a quiet readable background for labels over the live spectrum.
fn axis_pill(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: iced::Border {
                radius: 3.0.into(),
                ..iced::Border::default()
            },
            ..renderer::Quad::default()
        },
        theme::PLOT.window.scale_alpha(0.7),
    );
}

/// Anchors ticks to their frequency and turns endpoint labels inward, leaving the stereo-letter gutter clear.
fn frequency_label_bounds(
    frequency: f64,
    plot: Rectangle,
    outer: Rectangle,
    size: Size,
    scale: FrequencyScale,
) -> Option<Rectangle> {
    let area = Rectangle::new(
        Point::new(plot.x, plot.y + plot.height),
        Size::new(plot.width, (outer.y + outer.height - plot.y - plot.height).max(0.0)),
    );
    contained_label(
        Point::new(frequency_x(frequency, plot, scale), area.center_y()),
        size,
        area,
    )
}

/// Right-aligns L/C/R to a common gutter edge and keeps endpoint letters within the widget.
fn position_label_bounds(y: f32, plot: Rectangle, outer: Rectangle, size: Size) -> Option<Rectangle> {
    let area = Rectangle::new(
        outer.position(),
        Size::new((plot.x - outer.x - LABEL_GAP).max(0.0), outer.height),
    );
    contained_label(Point::new(size.width.mul_add(-0.5, area.x + area.width), y), size, area)
}

/// Reserves a small gap around all visible labels, including annotations in neighboring rows.
fn overlaps_labels(candidate: Rectangle, occupied: &[Rectangle]) -> bool {
    occupied.iter().any(|other| {
        candidate.x < other.x + other.width + LABEL_GAP
            && candidate.x + candidate.width + LABEL_GAP > other.x
            && candidate.y < other.y + other.height + LABEL_GAP
            && candidate.y + candidate.height + LABEL_GAP > other.y
    })
}

/// Tries both sides of a marker before omitting a pill that would overlap a neighboring annotation.
fn crossover_label_bounds(line_x: f32, plot: Rectangle, text_size: Size, occupied: &[Rectangle]) -> Option<Rectangle> {
    let size = Size::new(LABEL_GAP.mul_add(2.0, text_size.width), text_size.height + LABEL_GAP);
    let center_y = size.height.mul_add(-0.5, plot.y + plot.height - PILL_BOTTOM_INSET);
    let right = size.width.mul_add(0.5, line_x + LABEL_GAP);
    let left = size.width.mul_add(-0.5, line_x - LABEL_GAP);
    let centers = if line_x + LABEL_GAP + size.width <= plot.x + plot.width {
        [right, left]
    } else {
        [left, right]
    };
    centers
        .into_iter()
        .filter_map(|center_x| contained_label(Point::new(center_x, center_y), size, plot))
        .find(|candidate| !overlaps_labels(*candidate, occupied))
}

/// Draws a complete, measured crossover pill without changing its marker's pointer target.
fn crossover_label(
    renderer: &mut impl text::Renderer<Font = iced::Font>,
    label: String,
    pill: Rectangle,
    active: bool,
    viewport: &Rectangle,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: pill,
            border: iced::Border {
                radius: theme::CONTROL_RADIUS.into(),
                ..iced::Border::default()
            },
            ..renderer::Quad::default()
        },
        theme::PLOT.window.scale_alpha(0.7),
    );
    label_at(
        renderer,
        label,
        pill,
        theme::PLOT.caution.scale_alpha(if active { 1.0 } else { 0.55 }),
        viewport,
    );
}

/// Keeps the complete thickness of endpoint guides inside the plot instead of extending into its gutters.
fn guide_bounds(guide: Rectangle, plot: Rectangle) -> Rectangle {
    let size = Size::new(guide.width.min(plot.width), guide.height.min(plot.height));
    Rectangle::new(
        Point::new(
            guide.x.clamp(plot.x, plot.x + plot.width - size.width),
            guide.y.clamp(plot.y, plot.y + plot.height - size.height),
        ),
        size,
    )
}

/// Couples centered text with its matching renderer anchor so placement tests exercise the production geometry.
fn label_placement(content: String, bounds: Rectangle) -> LabelPlacement {
    LabelPlacement {
        text: label_text(content, bounds.size()),
        anchor: bounds.center(),
    }
}
