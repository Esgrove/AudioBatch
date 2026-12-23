//! Tests that the view builds in every state and keeps the focus of its controls while its parts change.

use iced::advanced::widget::{Tree, tree};
use iced_baseview as iced;
use ms_control_dsp::StripLayout;

use super::scope::options::ScopeChange;
use super::tests::Fixture;
use super::*;
use crate::params::{BAND_COUNT_PARAMETER, MID_PARAMETER, Parameters};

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
