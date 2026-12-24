//! Tests that a responsive layout keeps focused fields and the saved layout.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Id, Operation, Tree, tree};
use iced::futures::executor::block_on;
use iced::runtime::user_interface::{Cache, UserInterface};
use plugin_shared_ui::gpu_test_device;

use super::*;
use crate::editor::band_channel_ids;
use crate::params::{EditorBinding, Parameters};

/// Counts any accidental host edit while responsive view trees are reconciled.
#[derive(Default)]
struct Binding {
    edits: Cell<usize>,
}

/// Channel names reported by the production widget tree, including disabled actions.
#[derive(Default)]
struct ChannelNames {
    names: Vec<String>,
}

/// Iced's native text input state, matched by tree tag to focus fields directly.
type NativeInputState = iced::widget::text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;

impl EditorBinding for Binding {
    fn begin_edit(&self, _: u32) {
        self.edits.set(self.edits.get() + 1);
    }
    fn set_value(&self, _: u32, _: f64) {
        self.edits.set(self.edits.get() + 1);
    }
    fn end_edit(&self, _: u32) {
        self.edits.set(self.edits.get() + 1);
    }
}

impl Operation for ChannelNames {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, id: Option<&Id>, _: Rectangle, label: &str) {
        if (36..48).any(|switch| id == Some(&Id::from(format!("channel-switch-{switch}")))) {
            self.names.push(label.to_owned());
        }
    }
}

/// Focuses native fields directly, without a device or replacing production widget state.
fn focus_native_inputs(tree: &mut Tree) -> usize {
    let own = usize::from(tree.tag == tree::Tag::of::<NativeInputState>());
    if own > 0 {
        tree.state.downcast_mut::<NativeInputState>().focus();
    }
    own + tree.children.iter_mut().map(focus_native_inputs).sum::<usize>()
}

/// Counts retained native focus after Iced reconciles a breakpoint-dependent production view.
fn focused_native_inputs(tree: &Tree) -> usize {
    let own = usize::from(
        tree.tag == tree::Tag::of::<NativeInputState>() && tree.state.downcast_ref::<NativeInputState>().is_focused(),
    );
    own + tree.children.iter().map(focused_native_inputs).sum::<usize>()
}

/// The minimum strip exposes all three names to Iced even when the input is mono.
#[test]
fn channel_names_are_independent_of_input_layout() {
    let _exclusive = gpu_test_device::exclusive();
    let mut renderer = block_on(<iced::Renderer as Headless>::new(
        theme::TEXT,
        theme::LABEL_SIZE.into(),
        None,
    ))
    .expect("native GPU adapter");
    let mut processor = image_control_dsp::Imager::new();
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        processor.shared(),
        Rc::new(Binding::default()),
    );
    let ranges = state.band_frequency_ranges();
    for (channels, compact) in [(1, false), (2, false), (1, true), (2, true)] {
        processor.set_channels(channels);
        state.compact_bands = compact;
        let sections = state.sections(Size::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1));
        let headings = layout::BandHeadings::new(sections.strip_width, &ranges);
        for (band, range) in ranges.iter().enumerate() {
            let strip = state.band_strip(band, sections.with_band_headings(headings), headings, range);
            let mut interface = UserInterface::build(
                strip,
                Size::new(sections.strip_width, sections.band),
                Cache::new(),
                &mut renderer,
            );
            let mut names = ChannelNames::default();
            interface.operate(&renderer, &mut names);
            assert_eq!(
                names.names,
                ["Swap L/R", "Invert Left", "Invert Right"].map(|action| format!("Band {} {action}", band + 1))
            );
        }
    }
}

/// Each switch is a single host gesture and an independently reversible sound edit.
#[test]
fn band_channel_switches_follow_input_and_history() {
    let binding = Rc::new(Binding::default());
    let mut processor = image_control_dsp::Imager::new();
    let mut state = EditorState::for_host_test(Arc::new(Parameters::default()), processor.shared(), binding.clone());
    for band in 0..4 {
        for (offset, id) in band_channel_ids(band).into_iter().enumerate() {
            assert_eq!(id, (36 + band * 3 + offset) as u32);
            let edits = binding.edits.get();
            let toggle = || Message::Control(ControlMessage::Toggle(id));
            processor.set_channels(1);
            let _ = state.update(toggle());
            assert_eq!(binding.edits.get(), edits);
            processor.set_channels(2);
            let _ = state.update(toggle());
            assert_eq!(binding.edits.get(), edits + 3);
            processor.set_channels(1);
            let _ = state.update(Message::Control(ControlMessage::Reset(id)));
            assert_eq!(state.parameters.get(id), Some(1.0));
            processor.set_channels(2);
            let _ = state.update(Message::Control(ControlMessage::Undo));
            assert_eq!(state.parameters.get(id), Some(0.0));
        }
    }
}

#[test]
fn responsive_header_retains_output_focus_and_the_saved_toolbar_preference() {
    let binding = Rc::new(Binding::default());
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    state.toolbar_shown = false;
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let mut tree = Tree::new(state.header(1000.0).as_widget());
    assert_eq!(focus_native_inputs(&mut tree), 1);
    for width in [1600.0, 760.0, 4096.0, 1000.0] {
        tree.diff(state.header(width).as_widget());
        assert_eq!(focused_native_inputs(&tree), 1, "header width {width}");
        assert!(!state.toolbar_shown);
    }
    let _ = state.update(Message::Resize);
    assert_eq!(state.sound.numeric_draft().expect("retained draft").text, "6 dB");
    assert_eq!(binding.edits.get(), 0);
}

#[test]
fn responsive_band_heading_retains_native_fields_when_width_and_crossovers_change() {
    {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        for bytes in [theme::ROBOTO, theme::ROBOTO_SEMIBOLD] {
            system.load_font(bytes.into());
        }
    }
    let binding = Rc::new(Binding::default());
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    let id = band_parameter_id(0, 0).expect("band Mid");
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(id, "6 dB".into())));
    let ranges = state.band_frequency_ranges();
    let sections = state.sections(Size::new(1000.0, 764.0));
    let headings = layout::BandHeadings::new(sections.strip_width, &ranges);
    assert!(!headings.inline);
    let mut tree = Tree::new(
        state
            .band_strip(
                0,
                sections.with_band_headings(headings),
                headings,
                ranges.first().expect("first band range"),
            )
            .as_widget(),
    );
    assert_eq!(focus_native_inputs(&mut tree), 5);
    for width in [1600.0, 760.0, 4096.0, 1000.0] {
        let sections = state.sections(Size::new(width, 764.0));
        let headings = layout::BandHeadings::new(sections.strip_width, &ranges);
        tree.diff(
            state
                .band_strip(
                    0,
                    sections.with_band_headings(headings),
                    headings,
                    ranges.first().expect("first band range"),
                )
                .as_widget(),
        );
        assert_eq!(focused_native_inputs(&tree), 5, "band width {width}");
    }
    let threshold = (760..=4096)
        .find(|width| {
            let sections = state.sections(Size::new(*width as f32, 764.0));
            layout::BandHeadings::new(sections.strip_width, &ranges).inline
        })
        .expect("headings fit a supported width");
    let sections = state.sections(Size::new(threshold as f32, 764.0));
    let headings = layout::BandHeadings::new(sections.strip_width, &ranges);
    assert!(headings.inline);
    tree.diff(
        state
            .band_strip(
                0,
                sections.with_band_headings(headings),
                headings,
                ranges.first().expect("first band range"),
            )
            .as_widget(),
    );
    for (id, frequency) in crate::params::CROSSOVER_PARAMETERS
        .into_iter()
        .zip([1000.0, 4000.0, 15_000.0])
    {
        let spec = parameter_spec(id).expect("crossover");
        state.parameters.set(id, spec.plain_to_normalized(frequency));
    }
    let ranges = state.band_frequency_ranges();
    let sections = state.sections(Size::new(threshold as f32, 764.0));
    let headings = layout::BandHeadings::new(sections.strip_width, &ranges);
    assert!(!headings.inline);
    tree.diff(
        state
            .band_strip(
                0,
                sections.with_band_headings(headings),
                headings,
                ranges.first().expect("first band range"),
            )
            .as_widget(),
    );
    assert_eq!(focused_native_inputs(&tree), 5);
    let _ = state.update(Message::Refresh);
    assert_eq!(state.sound.numeric_draft().expect("retained draft").text, "6 dB");
    assert_eq!(binding.edits.get(), 0);
}

#[test]
fn resizing_compact_bands_and_the_full_band_panel_keeps_the_numeric_entry_open() {
    let binding = Rc::new(Binding::default());
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    let id = band_parameter_id(0, 0).expect("band Mid");
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(id, "6 dB".into())));
    // The narrow strip shows short names, and the wide one full names beside the open entry.
    let mut tree = Tree::new(state.compact_band(0, 180.0).as_widget());
    assert_eq!(focus_native_inputs(&mut tree), 1);
    for width in [600.0, 180.0, 1000.0, 240.0] {
        tree.diff(state.compact_band(0, width).as_widget());
        assert_eq!(focused_native_inputs(&tree), 1, "compact band width {width}");
    }

    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        FULL_BAND_MID_PARAMETER,
        "3 dB".into(),
    )));
    let edits = binding.edits.get();
    state.full_band_open = true;
    let mut tree = Tree::new(state.full_band_panel(Size::new(260.0, 700.0)).as_widget());
    let fields = focus_native_inputs(&mut tree);
    assert_eq!(fields, 3);
    // A short panel drops its correlation meter and history, which must not replace the value fields.
    for height in [200.0, 1200.0, 300.0, 700.0] {
        tree.diff(state.full_band_panel(Size::new(260.0, height)).as_widget());
        assert_eq!(focused_native_inputs(&tree), fields, "panel height {height}");
    }
    let _ = state.update(Message::Resize);
    assert_eq!(state.sound.numeric_draft().expect("retained draft").text, "3 dB");
    assert_eq!(binding.edits.get(), edits);
}
