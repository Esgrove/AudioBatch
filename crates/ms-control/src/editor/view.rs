//! The editor as a tree of Iced widgets: its header, its toolbar, and the callouts over its cards.

use std::borrow::Cow;

use iced::widget::{Space, Stack, container, mouse_area, text, tooltip};
use iced::{Element, Length, Rectangle, Size};
use iced_baseview as iced;
use plugin_shared_ui::controls::{
    Chrome, Dimmed, Symbol, at, control, hint, modal_background, preset_panel, processing_toolbar, segments,
    shortcut_modifier,
};
use plugin_shared_ui::menu::{MenuArea, context_menu};
use plugin_shared_ui::sound_editor::ControlMessage;
use plugin_shared_ui::theme::{self, ColorRole};

use super::choices::listen_choice;
use super::hints::parameter_hint;
use super::layout::{ContentLayout, HeaderLayout, rectangle};
use super::menus::{MenuTarget, with_menu};
use super::settings::{SETTINGS_WIDTH, settings};
use super::{EditorState, LISTEN_DELTA, Message};
use crate::params::{
    BYPASS_PARAMETER, DELTA_PARAMETER, LISTEN_PARAMETER, MONO_PARAMETER, PAN_LAW_PARAMETER, SOUND_SCHEMA,
};

/// Top of the callouts, below the header.
const CALLOUT_TOP: f32 = 44.0;
/// Smallest gap between a callout and the edge of the window.
const CALLOUT_MARGIN: f32 = 8.0;
/// Gap between the toolbar and the presets below it.
const PRESETS_GAP: f32 = 4.0;
/// Width of the presets.
const PRESETS_WIDTH: f32 = 430.0;

/// Look and command of a button that shows a switch.
pub struct SwitchButton {
    /// Parameter of the switch.
    pub id: u32,
    /// Text of the button.
    pub label: &'static str,
    /// Command of a click.
    pub message: Message,
    /// Whether the button is lit.
    pub is_on: bool,
    /// Color of the lit button.
    pub accent: ColorRole,
    /// Color of the surface behind the button.
    pub surface: ColorRole,
}

impl EditorState {
    /// Builds the whole editor.
    ///
    /// Every part keeps its place in the outer stack,
    /// so a part that comes or goes leaves the focus and the meters of the others alone.
    pub fn view(&self) -> Element<'_, Message> {
        let layout = self.content_layout();
        let effects = self.effects();
        let active = self
            .parameters
            .with_editing(|editing, values| editing.comparison(values).active);
        let toolbar = processing_toolbar(active, self.sound.preset_label()).map(Message::Control);
        let mut content = filling_stack()
            .push(self.header(&layout.header, effects.is_effective(MONO_PARAMETER)))
            .push(at(toolbar, layout.toolbar))
            .push(self.control_cards(layout.controls.as_ref(), effects))
            .push(self.meters_card(&layout.meters, effects))
            .push(self.scope_handle(layout.scope_handle));
        if let (Some(card), Some(feed)) = (layout.scope, &self.scope.feed) {
            content = content.push(self.scope_card(card, feed));
        }
        self.with_callouts(content.into(), &layout)
    }

    /// Returns the explanation of a parameter's control.
    pub fn explanation(&self, id: u32) -> Cow<'static, str> {
        let pan_law = SOUND_SCHEMA
            .parameter(PAN_LAW_PARAMETER)
            .map_or_else(String::new, |spec| {
                spec.format(self.sound.normalized(PAN_LAW_PARAMETER))
            });
        parameter_hint(id, &pan_law)
    }

    /// Builds the button of a switch with its explanation.
    pub fn switch_button(&self, button: SwitchButton, is_effective: bool, bounds: Rectangle) -> Element<'_, Message> {
        let explanation = self.explanation(button.id);
        let content = control(
            button.label,
            bounds.width,
            Some(button.message),
            button.is_on,
            button.accent,
        );
        let content = hint(
            Dimmed::new(content, !is_effective).surface(button.surface),
            explanation,
            tooltip::Position::Bottom,
        );
        at(with_menu(MenuTarget::Button(button.id), content), bounds)
    }

    /// Builds the product name, the icon buttons, and the listening controls.
    fn header(&self, bounds: &HeaderLayout, mono_is_effective: bool) -> Element<'_, Message> {
        let title = text("MS Control")
            .font(theme::BOLD)
            .size(theme::TITLE_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .style(theme::colored(ColorRole::TextStrong));
        let caption = text("Listen")
            .size(theme::LABEL_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .style(theme::colored(ColorRole::TextSecondary));
        let (can_undo, can_redo) = self
            .parameters
            .with_editing(|editing, _| (editing.can_undo(), editing.can_redo()));
        let undo = if can_undo {
            "Undo the last processing edit"
        } else {
            "No processing edit to undo"
        };
        let redo = if can_redo {
            "Redo the last undone processing edit"
        } else {
            "No processing edit to redo"
        };
        let switch = |id, label, message, is_on, accent| SwitchButton {
            id,
            label,
            message,
            is_on,
            accent,
            surface: ColorRole::Window,
        };
        let toggle = |id| Message::Control(ControlMessage::Toggle(id));
        let delta_is_on = self.is_on(DELTA_PARAMETER) || self.listen() == LISTEN_DELTA;
        filling_stack()
            .push(at(container(title).center_y(Length::Fill), bounds.title))
            .push(settings_button(false, bounds.settings))
            .push(icon_button(
                Symbol::Undo,
                "header-undo",
                can_undo.then_some(Message::Control(ControlMessage::Undo)),
                undo,
                bounds.undo,
            ))
            .push(icon_button(
                Symbol::Redo,
                "header-redo",
                can_redo.then_some(Message::Control(ControlMessage::Redo)),
                redo,
                bounds.redo,
            ))
            .push(at(
                container(caption)
                    .align_right(Length::Fill)
                    .align_y(iced::Alignment::Center)
                    .height(Length::Fill),
                bounds.listen_caption,
            ))
            .push(at(
                hint(
                    segments(listen_choice(self), bounds.listen.width),
                    self.explanation(LISTEN_PARAMETER),
                    tooltip::Position::Bottom,
                ),
                bounds.listen,
            ))
            .push(self.switch_button(
                switch(
                    MONO_PARAMETER,
                    "Mono",
                    toggle(MONO_PARAMETER),
                    self.is_on(MONO_PARAMETER),
                    ColorRole::Accent,
                ),
                mono_is_effective,
                bounds.mono,
            ))
            .push(self.switch_button(
                switch(
                    DELTA_PARAMETER,
                    "Delta",
                    Message::Delta,
                    delta_is_on,
                    ColorRole::Caution,
                ),
                true,
                bounds.delta,
            ))
            .push(self.switch_button(
                switch(
                    BYPASS_PARAMETER,
                    "Bypass",
                    toggle(BYPASS_PARAMETER),
                    self.is_on(BYPASS_PARAMETER),
                    ColorRole::Alert,
                ),
                true,
                bounds.bypass,
            ))
            .into()
    }

    /// Puts Settings, the presets, or the open menu over the content, which then takes no input.
    fn with_callouts<'a>(&'a self, content: Element<'a, Message>, layout: &ContentLayout) -> Element<'a, Message> {
        let ContentLayout { header, toolbar, .. } = layout;
        let size = self.size();
        let is_covered = self.sound.modal_shown() || self.menu.is_some();
        let content = MenuArea::new(content, |opening| Message::OpenMenu(MenuTarget::Editor, opening)).outermost();
        let mut layers = filling_stack().push(modal_background(content, is_covered));
        if self.sound.settings_shown {
            let left = SETTINGS_WIDTH.mul_add(-0.5, header.settings.center_x());
            let height = size.height - CALLOUT_TOP - CALLOUT_MARGIN;
            let bounds = rectangle(left.max(CALLOUT_MARGIN), CALLOUT_TOP, SETTINGS_WIDTH, height);
            layers = layers
                .push(outside(Message::CloseDialog))
                .push(at(mouse_area(settings(self)).on_press(Message::Ignore), bounds))
                .push(settings_button(true, header.settings));
        }
        if self.sound.presets.shown {
            let top = toolbar.y + toolbar.height + PRESETS_GAP;
            let bounds = rectangle(
                (size.width - PRESETS_WIDTH).max(0.0) * 0.5,
                top,
                PRESETS_WIDTH,
                size.height - top - CALLOUT_MARGIN,
            );
            layers = layers
                .push(outside(Message::Control(ControlMessage::CancelPreset)))
                .push(at(preset_panel(&self.sound.presets).map(Message::Control), bounds));
        }
        if let Some(menu) = &self.menu {
            layers = layers.push(context_menu(menu, |event| Message::Menu(Box::new(event))));
        }
        container(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::background)
            .into()
    }
}

/// Creates a stack that fills the window, whose children stand at their places in it.
pub fn filling_stack<'a>() -> Stack<'a, Message> {
    Stack::new().width(Length::Fill).height(Length::Fill)
}

/// Builds an icon button with its explanation.
pub fn icon_button(
    symbol: Symbol,
    name: &'static str,
    message: Option<Message>,
    explanation: impl Into<String>,
    bounds: Rectangle,
) -> Element<'static, Message> {
    let button = Chrome::new(symbol, Size::new(bounds.width, bounds.height), message, false).id(name);
    at(hint(button, explanation, tooltip::Position::Bottom), bounds)
}

/// Builds the gear that opens Settings, or closes them over an open callout.
fn settings_button(is_open: bool, bounds: Rectangle) -> Element<'static, Message> {
    let size = Size::new(bounds.width, bounds.height);
    let button = Chrome::new(Symbol::Settings, size, Some(Message::Settings), is_open).id("header-settings");
    let explanation = format!("Settings ({}+comma)", shortcut_modifier());
    at(hint(button, explanation, tooltip::Position::Bottom), bounds)
}

/// Covers everything around a callout, so that a press beside it closes it.
fn outside(message: Message) -> Element<'static, Message> {
    mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(message)
        .into()
}
