//! Tests that the view builds in every state and keeps the focus of its controls while its parts change.

use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{black_box, focusable};
use iced::advanced::widget::{Tree, tree};
use iced::futures::executor::block_on;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::runtime::user_interface::{Cache, UserInterface};
use iced::{Event, Point, Rectangle, mouse};
use iced_baseview as iced;
use ms_control_dsp::StripLayout;
use plugin_shared_ui::{gpu_test_device, theme};

use super::scope::options::ScopeChange;
use super::tests::Fixture;
use super::*;
use crate::params::{BAND_COUNT_PARAMETER, BAND_PARAMETERS, MID_PARAMETER, Parameters};

/// State of Iced's own text input, found by its tag.
type InputState = iced::widget::text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;

/// Returns the number of value entries in a view, after focusing the first one when asked.
fn inputs(tree: &mut Tree, focus: &mut bool) -> usize {
    let is_input = tree.tag == tree::Tag::of::<InputState>();
    if is_input && std::mem::take(focus) {
        tree.state.downcast_mut::<InputState>().focus();
    }
    usize::from(is_input)
        + tree
            .children
            .iter_mut()
            .map(|child| inputs(child, focus))
            .sum::<usize>()
}

/// Returns the number of focused value entries in a view.
fn focused(tree: &Tree) -> usize {
    let is_focused = tree.tag == tree::Tag::of::<InputState>() && tree.state.downcast_ref::<InputState>().is_focused();
    usize::from(is_focused) + tree.children.iter().map(focused).sum::<usize>()
}

/// Every band adds its three trims, every band but the highest its crossover, and the cards have six sliders.
#[test]
fn the_view_shows_the_controls_of_the_shown_bands() {
    let mut editor = Fixture::new(Parameters::new());
    for (choice, bands) in [(0.0, 2), (1.0, 3), (2.0, 4)] {
        editor.automate(BAND_COUNT_PARAMETER, choice);
        let mut tree = Tree::new(editor.state.view());
        assert_eq!(inputs(&mut tree, &mut false), 6 + bands * 3 + bands - 1);
    }
}

/// Mono-to-stereo still has only one input. Automation must survive a disabled control.
#[test]
fn band_channel_switches_follow_input_and_history() {
    let mut editor = Fixture::new(Parameters::new());
    editor.automate(BAND_COUNT_PARAMETER, 2.0);
    for id in 36..48 {
        editor.automate(id, 1.0);
        for layout in [StripLayout::Mono, StripLayout::MonoToStereo] {
            editor.processor.set_layout(layout);
            editor.send(Message::Refresh);
            for command in [ControlMessage::Toggle(id), ControlMessage::Reset(id)] {
                editor.send(Message::Control(command));
                assert_eq!(editor.state.parameters.get(id), Some(1.0));
            }
        }
        editor.processor.set_layout(StripLayout::Stereo);
        editor.send(Message::Refresh);
        editor.send(Message::Control(ControlMessage::Toggle(id)));
        assert_eq!(editor.state.parameters.get(id), Some(0.0));
        assert_eq!(editor.host.gestures.borrow().last(), Some(&id));
        editor.send(Message::Control(ControlMessage::Undo));
        assert_eq!(editor.state.parameters.get(id), Some(1.0));
    }
}

/// Bands, dimming, and the scope come and go without taking the focus from a value entry.
#[test]
fn changes_of_the_view_keep_the_focus() {
    let mut editor = Fixture::new(Parameters::new());
    editor.send(Message::Control(ControlMessage::NumericFocus(MID_PARAMETER)));
    let mut tree = Tree::new(editor.state.view());
    let _ = inputs(&mut tree, &mut true);
    assert_eq!(focused(&tree), 1);
    for choice in [2.0, 0.0] {
        editor.automate(BAND_COUNT_PARAMETER, choice);
        tree.diff(editor.state.view());
        assert_eq!(focused(&tree), 1);
    }
    for layout in [StripLayout::Mono, StripLayout::MonoToStereo, StripLayout::Stereo] {
        editor.processor.set_layout(layout);
        editor.send(Message::Refresh);
        tree.diff(editor.state.view());
        assert_eq!(focused(&tree), 1);
    }
    for shown in [true, false] {
        editor.change(ScopeChange::Shown(shown));
        tree.diff(editor.state.view());
        assert_eq!(focused(&tree), 1);
    }
}

/// Space reaches all three global switches and exactly the visible stereo band switches.
#[test]
fn channel_switch_keyboard_targets_follow_the_input() {
    let _exclusive = gpu_test_device::exclusive();
    let mut renderer = block_on(<iced::Renderer as Headless>::new(
        theme::TEXT,
        theme::LABEL_SIZE.into(),
        None,
    ))
    .expect("native GPU adapter");
    let press = Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(Named::Space),
        modified_key: Key::Named(Named::Space),
        physical_key: Physical::Code(Code::Space),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(740.0, 512.0);
    for layout in [StripLayout::Stereo, StripLayout::MonoToStereo, StripLayout::Mono] {
        editor.processor.set_layout(layout);
        editor.send(Message::Refresh);
        for bands in 2..=4 {
            editor.automate(BAND_COUNT_PARAMETER, f64::from(bands - 2));
            let mut interface = UserInterface::build(
                editor.state.view(),
                editor.host.window.get(),
                Cache::new(),
                &mut renderer,
            );
            for id in (18..21).chain(36..48) {
                let name = format!("channel-switch-{id}");
                interface.operate(&renderer, &mut black_box(&mut focusable::focus::<()>(name.into())));
                let mut messages = Vec::new();
                let _ = interface.update(
                    std::slice::from_ref(&press),
                    mouse::Cursor::Unavailable,
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                if id < 36 || (layout == StripLayout::Stereo && id < 36 + 3 * bands) {
                    assert!(
                        matches!(messages.as_slice(), [Message::Control(ControlMessage::Toggle(target))] if *target == id),
                        "{id}: {messages:?}"
                    );
                } else {
                    assert!(messages.is_empty(), "{layout:?} {bands} {id}: {messages:?}");
                }
            }
        }
    }
}

/// Arrow keys edit the band slider with the focus while the pointer is over another one,
/// whether the sliders of a band stand on one line, on two, or on a line each.
#[test]
fn arrow_keys_edit_only_the_focused_band_slider() {
    let _exclusive = gpu_test_device::exclusive();
    let mut renderer = block_on(<iced::Renderer as Headless>::new(
        theme::TEXT,
        theme::LABEL_SIZE.into(),
        None,
    ))
    .expect("native GPU adapter");
    let key = Key::Named(Named::ArrowUp);
    let press = Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(Code::ArrowUp),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });
    let mut editor = Fixture::new(Parameters::new());
    editor.automate(BAND_COUNT_PARAMETER, 1.0);
    for (height, lines) in [(512.0, 1), (640.0, 2), (1000.0, 3)] {
        editor.resize(1080.0, height);
        let rows = editor
            .state
            .content_layout()
            .controls
            .expect("shown controls")
            .bands
            .rows;
        let sliders: Vec<(u32, Rectangle)> = rows
            .iter()
            .zip(BAND_PARAMETERS)
            .flat_map(|(row, band)| [(band.mid, row.mid), (band.side, row.side), (band.width, row.width)])
            .collect();
        let mut tops: Vec<f32> = sliders.iter().take(3).map(|(_, bounds)| bounds.y).collect();
        tops.dedup();
        assert_eq!(tops.len(), lines, "lines of a band in a window of height {height}");

        let mut interface = UserInterface::build(
            editor.state.view(),
            editor.host.window.get(),
            Cache::new(),
            &mut renderer,
        );
        for &(focused, _) in &sliders {
            let name = format!("parameter-slider-{focused}");
            interface.operate(&renderer, &mut black_box(&mut focusable::focus::<()>(name.into())));
            for &(hovered, bounds) in &sliders {
                let pointer = Point::new(bounds.width.mul_add(0.25, bounds.x), bounds.center_y());
                let mut messages = Vec::new();
                let _ = interface.update(
                    std::slice::from_ref(&press),
                    mouse::Cursor::Available(pointer),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                assert!(
                    matches!(messages.as_slice(), [Message::Control(ControlMessage::Change(id, _))] if *id == focused),
                    "{messages:?} with the focus on {focused} and the pointer over {hovered} at height {height}"
                );
            }
        }
    }
}

/// The scope of a small window takes the place of the controls, and closing it brings them back.
#[test]
fn the_scope_takes_the_place_of_the_controls() {
    let mut editor = Fixture::new(Parameters::new());
    let mut tree = Tree::new(editor.state.view());
    let controls = inputs(&mut tree, &mut false);
    editor.resize(740.0, 512.0);
    for (shown, expected) in [(true, 0), (false, controls)] {
        editor.change(ScopeChange::Shown(shown));
        tree.diff(editor.state.view());
        assert_eq!(inputs(&mut tree, &mut false), expected);
    }
}

/// A callout goes over the content, whose controls keep their state below it.
#[test]
fn callouts_keep_the_content_below_them() {
    let mut editor = Fixture::new(Parameters::new());
    let mut tree = Tree::new(editor.state.view());
    let controls = inputs(&mut tree, &mut false);
    editor.send(Message::Settings);
    tree.diff(editor.state.view());
    assert_eq!(inputs(&mut tree, &mut false), controls);
    editor.send(Message::CloseDialog);
    editor.send(Message::Control(ControlMessage::Presets));
    assert!(editor.state.sound.presets.shown);
    tree.diff(editor.state.view());
    assert!(inputs(&mut tree, &mut false) > controls);
}
