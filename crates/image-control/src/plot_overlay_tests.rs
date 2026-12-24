//! Geometry tests of the axes, labels, and crossover markers.

use super::*;

/// Layout of a plot that reaches close to the panel edges.
const MAXIMIZED: PlotLayout = PlotLayout { maximized: true };

/// Loads production font bytes into the renderer's shared shaper without a GPU or desktop window.
pub(super) fn load_annotation_font() {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        iced::advanced::graphics::text::font_system()
            .write()
            .expect("renderer font system")
            .load_font(std::borrow::Cow::Borrowed(theme::ROBOTO));
    });
}

/// Checks complete rectangles, not just centers, so guides and text cannot leak into neighboring regions.
fn assert_contained(inner: Rectangle, outer: Rectangle) {
    let epsilon = 0.0001;
    assert!(inner.x >= outer.x - epsilon);
    assert!(inner.y >= outer.y - epsilon);
    assert!(inner.x + inner.width <= outer.x + outer.width + epsilon);
    assert!(inner.y + inner.height <= outer.y + outer.height + epsilon);
}

#[test]
fn renderer_text_anchor_is_the_rectangle_center_for_names_and_pills() {
    for bounds in [
        Rectangle::new(Point::new(72.0, 31.0), Size::new(90.0, 11.0)),
        Rectangle::new(Point::new(400.0, 220.0), Size::new(42.0, 15.0)),
    ] {
        let placement = label_placement("Low Mid".into(), bounds);
        assert_eq!(placement.anchor, bounds.center());
        assert_eq!(placement.text.bounds, bounds.size());
        assert_eq!(placement.text.align_x, text::Alignment::Center);
        assert_eq!(placement.text.align_y, iced::alignment::Vertical::Center);
        assert!((placement.text.size.0 - theme::ANNOTATION_SIZE).abs() < f32::EPSILON);
    }
}

#[test]
fn measured_band_names_center_between_markers_and_hide_in_narrow_bands() {
    load_annotation_font();
    let plot = Rectangle::new(Point::new(28.0, 30.0), Size::new(700.0, 200.0));
    let size = label_size("Low Mid");
    let label = band_label_bounds(100.0, 240.0, plot, size).expect("wide band");
    assert!((label.center_x() - 170.0).abs() < 0.0001);
    assert_contained(label, plot);
    assert!(band_label_bounds(100.0, 100.0 + size.width + LABEL_GAP, plot, size).is_none());
    assert!(band_label_bounds(100.0, 100.0, plot, size).is_none());
    assert!(band_label_bounds(100.0, 90.0, plot, size).is_none());
    let neighbor = band_label_bounds(240.0, 380.0, plot, label_size("High Mid")).expect("next band");
    assert!(!overlaps_labels(neighbor, &[label]));
}

/// The frame rate keeps to its own row, and the width pill of the band under it moves down.
#[test]
fn the_frame_rate_never_covers_a_band_name_or_its_width() {
    load_annotation_font();
    for width in 160_u16..1200 {
        let plot = Rectangle::new(Point::new(28.0, 30.0), Size::new(f32::from(width), 200.0));
        let rate = readout_bounds("240 FPS", frame_rate_area(plot));
        assert_contained(rate, plot);
        let edges: Vec<_> = [16.0, 100.0, 500.0, 5000.0, 20_000.0]
            .map(|frequency| frequency_x(frequency, plot, FrequencyScale::Logarithmic))
            .into();
        for (edge, name) in edges.windows(2).zip(super::super::layout::BAND_NAMES) {
            let Some(name) = band_label_bounds(edge[0], edge[1], plot, label_size(name)) else {
                continue;
            };
            assert!(!overlaps_labels(name, &[rate]), "name at width {width}");
            let size = label_size("Width 1.00");
            let free = width_label_bounds(edge[0], edge[1], name, plot, size, None);
            let pill = width_label_bounds(edge[0], edge[1], name, plot, size, Some(rate));
            assert_eq!(pill.is_some(), free.is_some(), "pill at width {width}");
            if let Some(pill) = pill {
                assert_contained(pill, plot);
                assert!(!overlaps_labels(pill, &[name, rate]), "pill at width {width}");
            }
        }
    }
}

#[test]
fn frequency_labels_keep_endpoints_inside_and_suppress_overlapping_narrow_ticks() {
    load_annotation_font();
    for width in [80.0, 160.0, 744.0, 984.0] {
        let outer = Rectangle::new(Point::new(8.0, 84.0), Size::new(width, 160.0));
        let plot = plot_bounds(outer);
        let labels = frequency_labels(plot, outer, FrequencyScale::Logarithmic);
        assert!(labels.iter().any(|(label, _)| label == "20"));
        assert!(labels.iter().any(|(label, _)| label == "20k"));
        let mut occupied = Vec::new();
        for (label, bounds) in &labels {
            assert_contained(*bounds, outer);
            assert!(bounds.y >= plot.y + plot.height);
            assert!(bounds.width >= label_size(label).width);
            assert!(!overlaps_labels(*bounds, &occupied));
            occupied.push(*bounds);
        }
        if width < 100.0 {
            assert!(labels.len() < LOG_GRID_FREQUENCIES.len());
        }
    }
    let outer = Rectangle::new(Point::new(8.0, 84.0), Size::new(744.0, 160.0));
    let plot = plot_bounds(outer);
    for frequency in [MIN_FREQUENCY, MAX_FREQUENCY] {
        let bounds = frequency_label_bounds(
            frequency,
            plot,
            outer,
            Size::new(40.0, 10.0),
            FrequencyScale::Logarithmic,
        )
        .expect("endpoint");
        assert_contained(bounds, outer);
    }
    let empty = Rectangle::with_size(Size::ZERO);
    assert_eq!(frequency_labels(empty, empty, FrequencyScale::Logarithmic), Vec::new());
}

#[test]
fn stereo_letters_share_a_right_aligned_gutter_and_clamp_at_both_ends() {
    let outer = Rectangle::new(Point::new(20.0, 40.0), Size::new(300.0, 90.0));
    let plot = Rectangle::new(Point::new(36.0, 42.0), Size::new(268.0, 86.0));
    let mut right_edges = Vec::new();
    for (y, width) in [(plot.y, 6.0), (plot.center_y(), 7.0), (plot.y + plot.height, 8.0)] {
        let bounds = position_label_bounds(y, plot, outer, Size::new(width, 12.0)).expect("gutter letter");
        assert_contained(bounds, outer);
        right_edges.push(bounds.x + bounds.width);
        assert!(bounds.x + bounds.width <= plot.x - LABEL_GAP);
    }
    assert!(right_edges.iter().all(|edge| (*edge - 32.0).abs() < 0.0001));
    let top = position_label_bounds(plot.y, plot, outer, Size::new(6.0, 12.0)).expect("top letter");
    let bottom = position_label_bounds(plot.y + plot.height, plot, outer, Size::new(8.0, 12.0)).expect("bottom letter");
    assert!((top.y - outer.y).abs() < 0.0001);
    assert!((bottom.y + bottom.height - outer.y - outer.height).abs() < 0.0001);
    assert!(position_label_bounds(plot.y, plot, outer, Size::new(20.0, 12.0)).is_none());
}

#[test]
fn endpoint_guides_keep_their_full_thickness_inside_the_plot() {
    for size in [Size::new(700.0, 200.0), Size::new(0.5, 0.25), Size::ZERO] {
        let plot = Rectangle::new(Point::new(28.0, 30.0), size);
        for guide in [
            Rectangle::new(Point::new(plot.x + plot.width, plot.y), Size::new(2.0, plot.height)),
            Rectangle::new(Point::new(plot.x, plot.y + plot.height), Size::new(plot.width, 1.0)),
        ] {
            assert_contained(guide_bounds(guide, plot), plot);
        }
    }
}

#[test]
fn adjacent_crossover_pills_try_opposite_sides_then_hide_instead_of_colliding() {
    let plot = Rectangle::new(Point::new(28.0, 30.0), Size::new(300.0, 200.0));
    let size = Size::new(32.0, 10.0);
    let first = crossover_label_bounds(180.0, plot, size, &[]).expect("first pill");
    let second = crossover_label_bounds(181.0, plot, size, &[first]).expect("opposite-side pill");
    assert!(first.x > 180.0);
    assert!(second.x + second.width < 181.0);
    assert!(!overlaps_labels(second, &[first]));
    assert!(crossover_label_bounds(182.0, plot, size, &[first, second]).is_none());
    for bounds in [first, second] {
        assert_contained(bounds, plot);
        let placement = label_placement("1k".into(), bounds);
        assert_eq!(placement.anchor, bounds.center());
    }
    let narrow = Rectangle::new(plot.position(), Size::new(32.0, 200.0));
    assert!(crossover_label_bounds(narrow.center_x(), narrow, size, &[]).is_none());
    let short = Rectangle::new(plot.position(), Size::new(300.0, 10.0));
    assert!(crossover_label_bounds(short.center_x(), short, size, &[]).is_none());
    let occupied = Rectangle::new(Point::new(plot.x, plot.y + 178.0), Size::new(plot.width, 15.0));
    assert!(crossover_label_bounds(180.0, plot, size, &[occupied]).is_none());
}

#[test]
fn production_font_metrics_fit_complete_crossover_text_at_both_plot_edges() {
    load_annotation_font();
    let plot = Rectangle::new(Point::new(28.0, 30.0), Size::new(700.0, 200.0));
    for label in ["20 Hz", "100 Hz", "1.00 kHz", "20.0 kHz"] {
        let size = label_size(label);
        assert!(size.width > 0.0);
        assert!(size.height > 0.0);
        for line_x in [plot.x, plot.x + plot.width] {
            let pill = crossover_label_bounds(line_x, plot, size, &[]).expect("edge pill");
            assert_contained(pill, plot);
            assert!(pill.width >= LABEL_GAP.mul_add(2.0, size.width));
            assert!(pill.height >= size.height + LABEL_GAP);
            let placement = label_placement(label.into(), pill);
            let paragraph = <iced::Renderer as text::Renderer>::Paragraph::with_text(placement.text.as_ref());
            assert!(paragraph.min_width() <= pill.width);
            assert!(paragraph.min_height() <= pill.height);
            assert_eq!(placement.anchor, pill.center());
        }
    }
}

/// Rebuilding in the other axis layout must not reuse a pointer origin from the previous plot rectangle.
#[test]
fn maximized_plot_discards_retained_pointer_drag_origins() {
    let crossovers = [100.0, 500.0, 5000.0];
    let make_overlay = || PlotOverlay::new(crossovers, std::convert::identity::<PlotEvent>);
    let element: Element<'_, PlotEvent> = make_overlay().into();
    let mut tree = tree::Tree::new(&element);
    let size = Size::new(932.0, 340.0);
    let bounds = plot_bounds(Rectangle::with_size(size));
    let point = Point::new(
        frequency_x(500.0, bounds, FrequencyScale::Logarithmic),
        bounds.center_y(),
    );
    let outcome = tree.state.downcast_mut::<PlotState>().input.update(
        &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        mouse::Cursor::Available(point),
        bounds,
        crossovers,
        FrequencyScale::Logarithmic,
        0,
        true,
    );
    assert_eq!(outcome.events.first(), Some(&PlotEvent::Begin(1)));
    let replacement: Element<'_, PlotEvent> = make_overlay().layout(MAXIMIZED).into();
    tree.diff(replacement.as_widget());
    let outcome = tree.state.downcast_mut::<PlotState>().input.update(
        &Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(point.x + 50.0, point.y),
        }),
        mouse::Cursor::Unavailable,
        MAXIMIZED.plot(Rectangle::with_size(size)),
        crossovers,
        FrequencyScale::Logarithmic,
        0,
        true,
    );
    assert!(
        outcome
            .events
            .iter()
            .all(|event| matches!(event, PlotEvent::HoverBand(_)))
    );
}

#[test]
fn maximized_plot_uses_shader_padding_and_keeps_axes_inside() {
    let outer = Rectangle::new(Point::new(8.0, 44.0), Size::new(984.0, 560.0));
    let plot = MAXIMIZED.plot(outer);
    assert_eq!(plot, Rectangle::new(Point::new(10.0, 46.0), Size::new(980.0, 556.0)));
    for scale in [FrequencyScale::Logarithmic, FrequencyScale::Mel] {
        let labels = maximized_frequency_labels(plot, scale);
        assert!(labels.iter().any(|(label, _)| label == "20"));
        assert!(labels.iter().any(|(label, _)| label == "20k"));
        let mut occupied = Vec::new();
        for (_, bounds) in labels {
            assert!(plot.contains(bounds.position()));
            assert!(bounds.x + bounds.width <= plot.x + plot.width);
            assert!(bounds.y + bounds.height <= plot.y + plot.height);
            assert!(!overlaps_labels(bounds, &occupied));
            occupied.push(bounds);
        }
    }
    assert_eq!(grid_frequencies(FrequencyScale::Logarithmic), LOG_GRID_FREQUENCIES);
    assert_eq!(grid_frequencies(FrequencyScale::Mel), MEL_GRID_FREQUENCIES);
}

/// Every labelled frequency has a line except the one at the end of the axis, which the edge of the plot marks.
#[test]
fn the_end_of_the_axis_has_no_grid_line() {
    for scale in [FrequencyScale::Logarithmic, FrequencyScale::Mel] {
        let labels = grid_frequencies(scale);
        let lines = grid_line_frequencies(scale);
        assert_eq!(lines, &labels[..labels.len() - 1]);
        assert!(lines.iter().all(|&frequency| frequency < MAX_FREQUENCY));
    }
}

/// The axis starts at 16 Hz, below the lowest crossover, which a pointer at the left edge still gives.
#[test]
fn the_axis_leaves_room_below_the_lowest_crossover() {
    let bounds = Rectangle::new(Point::new(28.0, 10.0), Size::new(900.0, 300.0));
    for (scale, room) in [
        (FrequencyScale::Logarithmic, 900.0 * 1.25_f32.ln() / 1250.0_f32.ln()),
        (FrequencyScale::Mel, 1.490),
    ] {
        let lowest = frequency_x(MIN_FREQUENCY, bounds, scale) - bounds.x;
        assert!((lowest - room).abs() < 0.01, "{lowest}");
        assert!((x_frequency(bounds.x, bounds, scale) - MIN_FREQUENCY).abs() < 1.0e-9);
        let left = Point::new(bounds.x + 1.0, bounds.center_y());
        let target = input::HoverTarget::at(left, bounds, [200.0, 500.0, 5000.0], scale);
        assert_eq!((target.marker, target.band), (None, Some(0)));
    }
}

#[test]
fn logarithmic_and_mel_axes_roundtrip_frequency_and_share_hit_geometry() {
    let bounds = Rectangle::new(Point::new(28.0, 10.0), Size::new(900.0, 300.0));
    for scale in [FrequencyScale::Logarithmic, FrequencyScale::Mel] {
        for &frequency in grid_frequencies(scale) {
            let x = frequency_x(frequency, bounds, scale);
            assert!((x_frequency(x, bounds, scale) - frequency).abs() < frequency * 0.000_01);
        }
        for (index, frequency) in [100.0, 500.0, 5000.0].into_iter().enumerate() {
            let cursor = mouse::Cursor::Available(Point::new(frequency_x(frequency, bounds, scale), bounds.center_y()));
            assert_eq!(hit_test(cursor, bounds, [100.0, 500.0, 5000.0], scale), Some(index));
        }
    }
}
