//! The card of the scope with its title row, and the handle that opens and closes it.

use iced::widget::{Space, Stack, container, tooltip};
use iced::{Element, Length, Rectangle, Size};
use iced_baseview as iced;
use plugin_shared_ui::controls::{Chrome, Dimmed, Direction, Symbol, at, control, hint};
use plugin_shared_ui::theme::{self, ColorRole};

use super::super::cards::panel;
use super::super::view::{filling_stack, icon_button};
use super::super::{EditorState, Message};
use super::ScopeMessage;
use super::card_layout::ScopeCardLayout;
use super::options::{ScopeChange, ScopeChoices, colors_name, display_name, rendering_name, shown_display, stepped};
use super::plot::ScopePlot;
use super::step_area::{StepArea, StepMessages};
use crate::editor_preferences::ScopeLayout;

impl EditorState {
    /// Builds the handle in the right margin that opens and closes the scope.
    pub fn scope_handle(&self, bounds: Rectangle) -> Element<'_, Message> {
        let shown = self.preferences().scope.shown;
        let handle = Chrome::new(
            Symbol::Disclosure(Direction::Right.pointing(shown)),
            bounds.size(),
            Some(ScopeChange::Shown(!shown).message()),
            false,
        )
        .id("scope-disclosure");
        let explanation = if shown {
            "Hide stereo scope"
        } else {
            "Show stereo scope"
        };
        at(hint(handle, explanation, tooltip::Position::Left), bounds)
    }

    /// Builds the card of the open scope. A mono output has no stereo image, so its card is dimmed.
    pub fn scope_card(&self, card: Rectangle) -> Element<'_, Message> {
        let layout = ScopeCardLayout::new(card);
        let preferences = self.preferences().scope;
        let quadrant = self.scope.selected_quadrant;
        let choices = ScopeChoices::new(&preferences, quadrant);
        let previous = stepped(&choices.display, true);
        let next = stepped(&choices.display, false);
        let is_grid = preferences.layout == ScopeLayout::Grid;
        let value = |label, message, explanation: &'static str, bounds: Rectangle| {
            let button = control(label, bounds.width, message, false, ColorRole::Accent);
            at(hint(button, explanation, tooltip::Position::Bottom), bounds)
        };
        let grid = Chrome::new(
            Symbol::Grid,
            Size::new(layout.grid.width, layout.grid.height),
            stepped(&choices.layout, false),
            is_grid,
        )
        .id("scope-grid");
        let content = filling_stack()
            .push(panel(layout.card))
            .push(icon_button(
                Symbol::Arrow(Direction::Left),
                "scope-previous",
                previous.clone(),
                "Previous display (Left)",
                layout.previous,
            ))
            .push(value(
                display_name(shown_display(&preferences, quadrant)),
                Some(Message::Scope(ScopeMessage::ListDisplays)),
                "Choose the display",
                layout.display,
            ))
            .push(icon_button(
                Symbol::Arrow(Direction::Right),
                "scope-next",
                next.clone(),
                "Next display (Right)",
                layout.next,
            ))
            .push(at(
                hint(grid, choices.layout.hint, tooltip::Position::Bottom),
                layout.grid,
            ))
            .push(value(
                colors_name(preferences.colors),
                stepped(&choices.colors, false),
                choices.colors.hint,
                layout.colors,
            ))
            .push(value(
                rendering_name(preferences.rendering),
                stepped(&choices.rendering, false),
                choices.rendering.hint,
                layout.rendering,
            ))
            .push(at(Self::scope_plot(is_grid.then_some(quadrant)), layout.plot));
        let has_image = self.effects().has_stereo_output();
        let steps = StepMessages {
            left: previous,
            right: next,
        };
        StepArea::new(Dimmed::new(content, !has_image), steps).into()
    }

    /// Builds the plot: its background and what is drawn over it.
    fn scope_plot(selected: Option<usize>) -> Element<'static, Message> {
        let background = container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::plot);
        Stack::new().push(background).push(ScopePlot { selected }).into()
    }
}
