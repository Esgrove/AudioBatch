//! Context menus of the editor elements.
//!
//! Every row carries the same message as the control, handle, or setting that it stands for,
//! so menu edits take the same way through history, host gestures, and the saved layout.

use iced::{Element, Task};
use iced_baseview as iced;
use plugin_shared_framework::ParameterSpec;
use plugin_shared_ui::menu::{
    ContextMenu, MenuArea, MenuEvent, MenuItem, MenuOpening, general_items, meter_items, parameter_button_items,
    parameter_slider_items,
};
use plugin_shared_ui::setting::{SettingToggle, persistence_choice};
use plugin_shared_ui::sound_editor::ControlMessage;

use super::choices::{analysis_choice, contrast_choice, display_choices, display_toggles, editor_choices};
use super::plot_overlay::{PlotEvent, target_at};
use super::{EditorState, Message, layout};
use crate::params::{BAND_CONTROL_COUNT, CROSSOVER_PARAMETERS, SOLO_FIELD, band_parameter_id, parameter_spec};

#[cfg(test)]
#[path = "editor_menu_tests.rs"]
mod tests;

/// Element that a context menu belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuTarget {
    /// Slider or value of a parameter.
    Slider(u32),
    /// Button of a switch parameter.
    Button(u32),
    /// Spectrogram with its crossovers and bands.
    Spectrogram,
    /// Correlation meter of a band or of the whole output.
    Correlation,
    /// History lane of a band.
    History,
    /// History lane of the full-band panel.
    FullBandHistory,
    /// Full-band panel or its rail, around their own controls.
    FullBandPanel,
    /// Peak meters and their scale.
    PeakMeters,
    /// Toolbar of the comparison and presets, and the divider above the band controls.
    Toolbar,
    /// Everything else.
    Editor,
}

impl EditorState {
    /// Opens the menu of an element, after finishing any other edit.
    /// A press on the value entry of a slider keeps the entry open instead.
    pub(super) fn open_menu(&mut self, target: MenuTarget, opening: MenuOpening) {
        let is_editing_target = matches!(target, MenuTarget::Slider(id) if self.sound.draft_of(id).is_some());
        if self.sound.modal_shown() || is_editing_target || self.sound.prepare_command().is_none() {
            return;
        }
        let mut items = self.menu_items(target, opening);
        items.extend(general_items(
            editor_choices(self),
            Message::Settings,
            Message::UserGuide,
        ));
        self.menu = ContextMenu::new(items, opening.anchor);
    }

    /// Closes the menu and runs the chosen command.
    pub(super) fn finish_menu(&mut self, event: MenuEvent<Message>) -> Task<Message> {
        self.menu = None;
        match event {
            MenuEvent::Chosen(message) => {
                // The host releases its own menu when it runs one of its commands.
                if !matches!(message, Message::HostMenu(_)) {
                    self.binding.dismiss_host_menu();
                }
                self.update(message)
            }
            MenuEvent::Dismissed => {
                self.binding.dismiss_host_menu();
                Task::none()
            }
        }
    }

    /// Closes the menu without a command, because a recall replaced what its rows describe.
    pub(super) fn discard_menu(&mut self) {
        if self.menu.take().is_some() {
            self.binding.dismiss_host_menu();
        }
    }

    /// Resets the band's sound as one undo step, leaving Solo, Link and unavailable channel switches alone.
    /// Parameters at their defaults open no gesture, so a band at its defaults keeps the redo branch.
    pub(super) fn reset_band(&mut self, band: usize) {
        let default = |id| parameter_spec(id).map_or(0.0, |spec| spec.default_normalized);
        let changed: Vec<u32> = (0..BAND_CONTROL_COUNT)
            .filter(|&field| field != SOLO_FIELD)
            .filter_map(|field| band_parameter_id(band, field))
            .chain(
                super::band_channel_ids(band)
                    .into_iter()
                    .filter(|_| self.shared.has_stereo_input()),
            )
            .filter(|&id| self.sound.normalized(id).to_bits() != default(id).to_bits())
            .collect();
        if changed.is_empty() {
            return;
        }
        self.sound.begin_group(changed);
        self.sound.change_group(default);
        self.sound.end_gesture();
    }

    /// Returns the rows of an element before the general ones.
    fn menu_items(&self, target: MenuTarget, opening: MenuOpening) -> Vec<MenuItem<Message>> {
        let toggles = display_toggles(self);
        let panel_history = toggles.full_band_history.label("Show panel history");
        match target {
            MenuTarget::Slider(id) => self.parameter_items(id, parameter_slider_items),
            MenuTarget::Button(id) => self.parameter_items(id, parameter_button_items),
            MenuTarget::Spectrogram => self.spectrogram_items(opening),
            MenuTarget::Correlation => vec![
                MenuItem::toggle(toggles.band_correlation),
                MenuItem::toggle(toggles.smooth_correlation.label("Smooth numbers")),
            ],
            MenuTarget::History => self.history_items(toggles.history.label("Show history")),
            MenuTarget::FullBandHistory => self.history_items(panel_history),
            MenuTarget::FullBandPanel => vec![
                MenuItem::toggle(toggles.full_band_panel.label("Show panel")),
                MenuItem::toggle(panel_history),
            ],
            MenuTarget::PeakMeters => meter_items(Message::ResetPeakHold, editor_choices(self)),
            MenuTarget::Toolbar => self.toolbar_items(),
            MenuTarget::Editor => Vec::new(),
        }
    }

    /// Returns the rows of a parameter's control and those that the host offers for the parameter.
    fn parameter_items(
        &self,
        id: u32,
        items: fn(ParameterSpec) -> Vec<MenuItem<ControlMessage>>,
    ) -> Vec<MenuItem<Message>> {
        let own = parameter_spec(id).map_or_default(items);
        own.into_iter()
            .map(|item| item.map(&Message::Control))
            .chain(self.host_items(id))
            .collect()
    }

    /// Returns the rows that the host offers for a parameter, after a separator.
    fn host_items(&self, id: u32) -> impl Iterator<Item = MenuItem<Message>> {
        let items = self.binding.host_menu(id).unwrap_or_default();
        std::iter::once(MenuItem::Separator).chain(MenuItem::from_host(items, Message::HostMenu))
    }

    /// Returns the rows of the spectrogram, starting with those of the crossover or band under the press.
    /// Stopped analysis has no input to choose.
    fn spectrogram_items(&self, opening: MenuOpening) -> Vec<MenuItem<Message>> {
        let display = self.shared.display_preferences();
        let mut items = self.plot_target_items(opening);
        items.push(MenuItem::Separator);
        if !self.analysis_stopped {
            items.push(MenuItem::choice(analysis_choice(self.shared.analysis_tap())));
        }
        let choices = display_choices(display);
        items.extend(
            [
                choices.colour.title("Colours"),
                choices.frequency_scale,
                choices.rendering,
                persistence_choice(display.persistence_seconds, Message::Persistence),
                contrast_choice(display),
            ]
            .map(MenuItem::choice),
        );
        let toggles = display_toggles(self);
        items.extend([
            MenuItem::toggle(toggles.maximize_spectrogram.label("Maximize")),
            MenuItem::toggle(toggles.position_profile.label("Position profile")),
            MenuItem::choice(choices.profile_range),
            MenuItem::toggle(toggles.stop_analysis.label("Stop analysis")),
            MenuItem::toggle(toggles.hide_spectrogram.label("Hide")),
            MenuItem::action("Reset appearance", Message::ResetAppearance),
        ]);
        items
    }

    /// Returns the commands of the crossover or band that was pressed, which stay theirs while the menu is open.
    /// A hidden spectrogram and one without analysis show neither.
    fn plot_target_items(&self, opening: MenuOpening) -> Vec<MenuItem<Message>> {
        let has_guides = !self.analysis_stopped && !self.spectrogram_hidden;
        let Some(press) = opening.press.filter(|_| has_guides) else {
            return Vec::new();
        };
        let mel_scale = self.shared.display_preferences().mel_scale;
        let target = target_at(press, opening.bounds, self.plot_layout(), self.crossovers(), mel_scale);
        if let Some(index) = target.marker {
            let reset = MenuItem::action("Reset crossover", Message::Plot(PlotEvent::Reset(index)));
            let host = CROSSOVER_PARAMETERS.get(index).map(|&id| self.host_items(id));
            return std::iter::once(reset).chain(host.into_iter().flatten()).collect();
        }
        let Some((band, solo)) = target
            .band
            .and_then(|band| Some((band, band_parameter_id(band, SOLO_FIELD)?)))
        else {
            return Vec::new();
        };
        let soloed = self.sound.normalized(solo) >= 0.5;
        let linked = self.sound.rules.linked.get(band).copied().unwrap_or_default();
        vec![
            MenuItem::toggle(SettingToggle::new(
                "Solo",
                soloed,
                Message::Control(ControlMessage::Select(solo, f64::from(!soloed))),
                "",
            )),
            MenuItem::toggle(SettingToggle::new("Link", linked, Message::Link(band, !linked), "")),
            MenuItem::action("Reset band", Message::ResetBand(band)),
        ]
    }

    /// Returns the rows of a history lane: the switch that shows it, and the span and readings of every lane.
    fn history_items(&self, shown: SettingToggle<Message>) -> Vec<MenuItem<Message>> {
        let choices = display_choices(self.shared.display_preferences());
        vec![
            MenuItem::toggle(shown),
            MenuItem::choice(choices.history_span.title("Span")),
            MenuItem::choice(choices.history_traces.title("Traces")),
        ]
    }

    /// Returns the rows of the toolbar and the divider.
    ///
    /// A wide header holds the toolbar whatever the preference says, so its switch would change nothing there.
    /// Compact controls and a hidden spectrogram have no divider, so they have no strip height to reset.
    fn toolbar_items(&self) -> Vec<MenuItem<Message>> {
        let is_inline = layout::Header::new(self.size().width).processing_toolbar.is_some();
        let toolbar = SettingToggle::new("Show toolbar", self.toolbar_shown, Message::Toolbar, "");
        let has_divider = !self.compact_bands && !self.spectrogram_hidden;
        (!is_inline)
            .then(|| MenuItem::toggle(toolbar))
            .into_iter()
            .chain(has_divider.then(|| MenuItem::action("Reset strip height", Message::ResetStripHeight)))
            .collect()
    }
}

/// Gives an element its context menu.
pub(super) fn with_menu<'a>(target: MenuTarget, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    MenuArea::new(content, move |opening| Message::OpenMenu(target, opening)).into()
}
