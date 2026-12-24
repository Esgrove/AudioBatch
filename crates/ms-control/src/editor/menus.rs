//! Context menus of the editor elements.
//!
//! Every row carries the same message as the control or setting that it stands for,
//! so menu edits take the same way through history, host gestures, and the saved project.

use iced::{Element, Point, Task};
use iced_baseview as iced;
use plugin_shared_framework::ParameterSpec;
use plugin_shared_ui::menu::{
    ContextMenu, MenuArea, MenuEvent, MenuItem, MenuOpening, general_items, meter_items, parameter_button_items,
    parameter_slider_items,
};
use plugin_shared_ui::sound_editor::ControlMessage;

use super::choices::{band_count_choice, crossover_choices, editor_choices, pan_law_choice};
use super::scope::options::{ScopeChange, ScopeChoices, ScopeToggles};
use super::{EditorState, Message};
use crate::editor_preferences::ScopeLayout;
use crate::params::{CROSSOVER_PARAMETERS, PAN_PARAMETER, SOUND_SCHEMA};

/// Element that a context menu belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuTarget {
    /// Slider or value of a parameter.
    Slider(u32),
    /// Button of a switch parameter.
    Button(u32),
    /// Card of the bands around its controls, and the number of bands.
    Bands,
    /// Peak meters and their scale.
    PeakMeters,
    /// Plot of the scope.
    ScopePlot,
    /// Card of the scope around its plot.
    ScopeCard,
    /// Button that steps through the colors of the scope.
    ScopeColors,
    /// Button that steps through the renderings of the scope.
    ScopeRendering,
    /// Everything else.
    Editor,
}

impl EditorState {
    /// Opens the menu of an element, whose own rows come before the general ones.
    /// A press on the value entry of a slider keeps the entry open instead.
    pub fn open_menu(&mut self, target: MenuTarget, opening: MenuOpening) {
        if matches!(target, MenuTarget::Slider(id) if self.sound.draft_of(id).is_some()) {
            return;
        }
        if let (MenuTarget::ScopePlot, Some(press)) = (target, opening.press) {
            self.select_pressed_quadrant(opening.bounds, press);
        }
        self.show_menu(opening.anchor, |state| {
            let mut items = state.menu_items(target);
            items.extend(general_items(
                editor_choices(state),
                Message::Settings,
                Message::UserGuide,
            ));
            items
        });
    }

    /// Opens a menu at a place, after finishing any other edit. Settings and the presets open none.
    pub fn show_menu(&mut self, anchor: Point, items: impl FnOnce(&Self) -> Vec<MenuItem<Message>>) {
        if !self.sound.modal_shown() && self.sound.prepare_command().is_some() {
            self.menu = ContextMenu::new(items(self), anchor);
        }
    }

    /// Closes the menu and runs the chosen command.
    pub fn finish_menu(&mut self, event: MenuEvent<Message>) -> Task<Message> {
        self.menu = None;
        match event {
            MenuEvent::Chosen(message) => {
                // The host releases its own menu when it runs one of its commands.
                if !matches!(message, Message::HostMenu(_)) {
                    self.binding.dismiss_host_menu();
                }
                self.apply(message)
            }
            MenuEvent::Dismissed => {
                self.binding.dismiss_host_menu();
                Task::none()
            }
        }
    }

    /// Closes the menu without a command, because a recall replaced what its rows describe.
    pub fn discard_menu(&mut self) {
        if self.menu.take().is_some() {
            self.binding.dismiss_host_menu();
        }
    }

    /// Returns the rows of an element before the general ones.
    fn menu_items(&self, target: MenuTarget) -> Vec<MenuItem<Message>> {
        match target {
            MenuTarget::Slider(id) => self.slider_items(id),
            MenuTarget::Button(id) => self.parameter_items(id, parameter_button_items),
            MenuTarget::Bands => std::iter::once(band_count_choice(self))
                .chain(crossover_choices(self))
                .map(MenuItem::choice)
                .collect(),
            MenuTarget::PeakMeters => meter_items(Message::ResetPeakHold, editor_choices(self)),
            MenuTarget::ScopePlot | MenuTarget::ScopeCard => self.scope_items(),
            MenuTarget::ScopeColors => MenuItem::options(self.scope_choices().colors),
            MenuTarget::ScopeRendering => MenuItem::options(self.scope_choices().rendering),
            MenuTarget::Editor => Vec::new(),
        }
    }

    /// Returns the rows of a slider, followed by the settings that shape what its parameter does.
    fn slider_items(&self, id: u32) -> Vec<MenuItem<Message>> {
        let mut items = self.parameter_items(id, parameter_slider_items);
        items.push(MenuItem::Separator);
        if id == PAN_PARAMETER {
            items.push(MenuItem::choice(pan_law_choice(self)));
        } else if CROSSOVER_PARAMETERS.contains(&id) {
            items.extend(crossover_choices(self).map(MenuItem::choice));
        }
        items
    }

    /// Returns the rows of a parameter's control and those that the host offers for the parameter.
    fn parameter_items(
        &self,
        id: u32,
        items: fn(ParameterSpec) -> Vec<MenuItem<ControlMessage>>,
    ) -> Vec<MenuItem<Message>> {
        let own = SOUND_SCHEMA.parameter(id).map_or_default(items);
        let host = self.binding.host_menu(id).unwrap_or_default();
        own.into_iter()
            .map(|item| item.map(&Message::Control))
            .chain(std::iter::once(MenuItem::Separator))
            .chain(MenuItem::from_host(host, Message::HostMenu))
            .collect()
    }

    /// Returns the settings of the scope with the display of the selected quadrant.
    /// The options that no shown display uses are disabled.
    fn scope_items(&self) -> Vec<MenuItem<Message>> {
        let ScopeChoices {
            layout,
            placement,
            display,
            rendering,
            colors,
            trace,
            persistence,
            gain,
            history_span,
        } = self.scope_choices();
        let ScopeToggles { paused, frame_rate, .. } = ScopeToggles::new(&self.preferences().scope);
        [
            layout,
            placement,
            display,
            rendering,
            colors,
            trace,
            persistence,
            gain,
            history_span,
        ]
        .map(MenuItem::choice)
        .into_iter()
        .chain([paused, frame_rate].map(MenuItem::toggle))
        .chain([MenuItem::action("Hide scope", ScopeChange::Shown(false).message())])
        .collect()
    }

    /// Describes the settings of the scope with the display of the selected quadrant.
    fn scope_choices(&self) -> ScopeChoices {
        ScopeChoices::new(&self.preferences().scope, self.scope.selected_quadrant)
    }

    /// Selects the quadrant of the grid below a press, as the other presses on the plot do.
    fn select_pressed_quadrant(&mut self, plot: iced::Rectangle, press: Point) {
        if self.preferences().scope.layout == ScopeLayout::Grid {
            self.scope.selected_quadrant = super::scope::quadrant_at(plot, press);
        }
    }
}

/// Gives an element its context menu.
pub fn with_menu<'a>(target: MenuTarget, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    MenuArea::new(content, move |opening| Message::OpenMenu(target, opening)).into()
}
