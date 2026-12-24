//! The card of the scope with its title row, and the handle that opens and closes it.

use std::cell::RefCell;
use std::rc::Rc;

use iced::widget::{Space, Stack, container, tooltip};
use iced::{Border, Element, Length, Rectangle, Size, Theme};
use iced_baseview as iced;
use ms_control_dsp::Listen;
use plugin_shared_ui::controls::{Chrome, Dimmed, Direction, Symbol, at, control, hint};
use plugin_shared_ui::particles::{ParticleStyle, particle_view};
use plugin_shared_ui::setting::SettingChoice;
use plugin_shared_ui::theme::ColorRole;

use super::super::cards::panel;
use super::super::layout::rectangle;
use super::super::menus::{MenuTarget, with_menu};
use super::super::view::{filling_stack, icon_button};
use super::super::{EditorState, Message};
use super::ScopeMessage;
use super::card_layout::ScopeCardLayout;
use super::feed::ScopeFeed;
use super::geometry::panes;
use super::options::{
    ScopeChange, ScopeChoices, colors_name, display_explanation, display_name, rendering_name, shown_display, stepped,
};
use super::plot::ScopePlot;
use super::step_area::{StepArea, StepMessages};
use crate::editor_preferences::{ScopeLayout, ScopeRendering};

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
    pub fn scope_card(&self, card: Rectangle, feed: &Rc<RefCell<ScopeFeed>>) -> Element<'_, Message> {
        // The places are relative to the card, so its focus and its veil end at its edges.
        let layout = ScopeCardLayout::new(rectangle(0.0, 0.0, card.width, card.height));
        let preferences = self.preferences().scope;
        let quadrant = self.scope.selected_quadrant;
        let choices = ScopeChoices::new(&preferences, quadrant);
        let previous = stepped(&choices.display, true);
        let next = stepped(&choices.display, false);
        let has_image = self.effects().has_stereo_output();
        let strip = self.strip();
        let is_side_soloed = has_image && strip.listen == Listen::Side && !strip.bypass;
        let is_grid = preferences.layout == ScopeLayout::Grid;
        let value = |label, message, explanation: &'static str, bounds: Rectangle| {
            let button = control(label, bounds.width, message, false, ColorRole::Accent);
            hint(button, explanation, tooltip::Position::Bottom)
        };
        let grid = Chrome::new(
            Symbol::Grid,
            Size::new(layout.grid.width, layout.grid.height),
            stepped(&choices.layout, false),
            is_grid,
        )
        .id("scope-grid");
        let mut content = filling_stack()
            .push(panel(layout.card))
            .push(icon_button(
                Symbol::Arrow(Direction::Left),
                "scope-previous",
                previous.clone(),
                "Previous display (Left)",
                layout.previous,
            ))
            .push(at(
                value(
                    display_name(shown_display(&preferences, quadrant)),
                    Some(Message::Scope(ScopeMessage::ListDisplays)),
                    display_explanation(shown_display(&preferences, quadrant)),
                    layout.display,
                ),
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
            .push(at(
                with_menu(
                    MenuTarget::ScopePlot,
                    scope_plot(ScopePlot {
                        feed: Rc::clone(feed),
                        panes: panes(&preferences, layout.plot.size()),
                        range: self.preferences().meter_range,
                        history_seconds: preferences.history_seconds,
                        is_solid: preferences.rendering == ScopeRendering::Solid,
                        has_image,
                        shows_frame_rate: preferences.show_fps,
                        is_side_soloed,
                        selected: is_grid.then_some(quadrant),
                    }),
                ),
                layout.plot,
            ));
        if let Some([colors, rendering]) = layout.looks {
            let look = |target, name, choice: &SettingChoice<Message>, bounds| {
                let button = value(name, stepped(choice, false), choice.hint, bounds);
                at(with_menu(target, button), bounds)
            };
            content = content
                .push(look(
                    MenuTarget::ScopeColors,
                    colors_name(preferences.colors),
                    &choices.colors,
                    colors,
                ))
                .push(look(
                    MenuTarget::ScopeRendering,
                    rendering_name(preferences.rendering),
                    &choices.rendering,
                    rendering,
                ));
        }
        let steps = StepMessages {
            left: previous,
            right: next,
        };
        let content = StepArea::new(Dimmed::new(content, !has_image), steps);
        at(with_menu(MenuTarget::ScopeCard, content), card)
    }
}

/// Builds the plot: the picture, or a plain background where no particles are drawn, and everything over it.
fn scope_plot(plot: ScopePlot) -> Element<'static, Message> {
    let picture = {
        let feed = plot.feed.borrow();
        (plot.has_image && feed.draws_particles()).then(|| feed.picture().clone())
    };
    let background: Element<'static, Message> = picture.map_or_else(
        || {
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_: &Theme| plain_picture())
                .into()
        },
        |picture| particle_view(picture).into(),
    );
    Stack::new().push(background).push(plot).into()
}

/// Returns the look of a plot without particles, which is that of an empty picture.
fn plain_picture() -> container::Style {
    let ParticleStyle {
        background,
        corner_radius,
        ..
    } = ParticleStyle::DEFAULT;
    container::Style::default()
        .background(background)
        .border(Border::default().rounded(corner_radius))
}
