//! Local history, comparison, preset, display, and plot command routing for the retained editor.

use super::plot_overlay::PlotEvent;
use super::{EditorState, Message, PlotGesture, layout, plot_overlay, presets};
use crate::params::{CROSSOVER_PARAMETERS, band_parameter_id, parameter_spec};

impl EditorState {
    /// Keeps preset modal commands separate from sound and display updates.
    pub(super) fn update_preset(&mut self, message: Message) {
        match message {
            Message::Presets => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.presets.shown = !self.presets.shown;
                if self.presets.shown {
                    self.start_preset(presets::Action::Refresh);
                }
            }
            Message::PresetName(name) => self.presets.name = name,
            Message::PresetPath(path) => self.presets.path = path,
            Message::PresetAction(action) => {
                if matches!(
                    action,
                    presets::Action::Save | presets::Action::Rename | presets::Action::Delete
                ) {
                    self.presets.confirmation = Some(action);
                } else {
                    self.start_preset(action);
                }
            }
            Message::ConfirmPreset => {
                if let Some(action) = self.presets.confirmation.take() {
                    self.start_preset(action);
                }
            }
            Message::CancelPreset => {
                self.presets.confirmation = None;
                self.presets.shown = false;
            }
            Message::PresetLoad(index) => self.load_preset(index),
            _ => {}
        }
    }

    /// Applies appearance controls independently of host sound automation.
    pub(super) fn update_display(&self, message: &Message) {
        let mut display = self.shared.display_preferences();
        match *message {
            Message::MelScale(enabled) => display.mel_scale = enabled,
            Message::SolidRendering(enabled) => display.solid_rendering = enabled,
            Message::PanMidpoint(value) => {
                display.pan_midpoint_db = value.round().clamp(3.0, 24.0);
                display.pan_edge_db = display.pan_edge_db.max(display.pan_midpoint_db + 3.0);
            }
            Message::PanEdge(value) => {
                display.pan_edge_db = value.round().clamp(12.0, 60.0);
                display.pan_midpoint_db = display.pan_midpoint_db.min(display.pan_edge_db - 3.0);
            }
            Message::SmoothCorrelation => display.smooth_correlation = !display.smooth_correlation,
            Message::ShowFps => display.show_fps = !display.show_fps,
            Message::Persistence(seconds) => display.persistence_seconds = seconds,
            Message::Contrast(contrast) => display.contrast = contrast,
            Message::Colour(color_mode) => display.color_mode = color_mode,
            Message::HistorySeconds(seconds) => display.history_seconds = seconds,
            Message::HistoryTraces(traces) => display.history_traces = traces,
            Message::ResetAppearance => display = image_control_dsp::DisplayPreferences::default(),
            _ => return,
        }
        self.set_display_preferences(display);
    }

    /// Handles view-only visibility and geometry commands without opening sound gestures.
    pub(super) fn update_layout(&mut self, message: &Message) {
        match *message {
            Message::DividerNudge(delta) => {
                self.band_height = (self.band_height + delta).clamp(layout::MIN_BAND_HEIGHT, 4096.0);
            }
            Message::HideSpectrogram => {
                self.spectrogram_hidden = !self.spectrogram_hidden;
                self.shared
                    .set_analysis_enabled(!self.analysis_stopped && !self.spectrogram_hidden);
            }
            Message::MaximizeSpectrogram => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.maximize_spectrogram = !self.maximize_spectrogram;
            }
            Message::StopAnalysis => {
                self.analysis_stopped = !self.analysis_stopped;
                self.shared
                    .set_analysis_enabled(!self.analysis_stopped && !self.spectrogram_hidden);
            }
            Message::Shortcuts => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.settings_shown = true;
                self.shortcuts_shown = !self.shortcuts_shown;
            }
            Message::CompactBands => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.divider_drag = None;
                self.compact_bands = !self.compact_bands;
            }
            Message::CloseSettings => {
                if self.presets.shown {
                    self.presets.shown = false;
                    self.presets.confirmation = None;
                } else if self.shortcuts_shown {
                    self.shortcuts_shown = false;
                } else {
                    self.settings_shown = false;
                }
            }
            Message::Toolbar => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.toolbar_shown = !self.toolbar_shown;
            }
            Message::Correlation => {
                self.correlation_shown = !self.correlation_shown;
                self.shared.set_correlation_enabled(self.metering_shown());
            }
            Message::FullBandPanel => self.toggle_full_band_panel(self.size()),
            Message::History => {
                self.history_shown = !self.history_shown;
                self.shared.set_correlation_enabled(self.metering_shown());
                // Hidden lanes forget their readings, so showing them again starts a fresh history.
                self.history.borrow_mut().clear();
                let size = self.size();
                let minimum = layout::minimum_height(self.history_shown);
                if size.height < minimum {
                    // A refused resize keeps the lanes and takes their height from the plot.
                    let _ = self.binding.request_resize(size.width as u32, minimum as u32);
                }
            }
            Message::Settings => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.settings_shown = !self.settings_shown;
            }
            Message::Tap(tap) if self.shared.analysis_tap() != tap => {
                self.shared.set_analysis_tap(tap);
                self.binding.mark_dirty();
            }
            _ => {}
        }
    }

    /// Opens the full-band panel, widening only a window narrower than the open panel's minimum,
    /// or collapses it to the rail, ending any edit of its sliders.
    /// A host that refuses the wider window keeps the rail rather than overflowing the layout.
    pub(super) fn toggle_full_band_panel(&mut self, size: iced_baseview::Size) {
        if self.full_band_open {
            self.finish_numeric();
            self.end_gesture();
        } else {
            let minimum = layout::minimum_width(true);
            if size.width < minimum && !self.binding.request_resize(minimum as u32, size.height as u32) {
                return;
            }
        }
        self.full_band_open = !self.full_band_open;
        self.shared.set_correlation_enabled(self.metering_shown());
    }

    /// Derives modified status from the source baseline rather than serializing a stale derived flag.
    pub(super) fn preset_label(&self) -> String {
        let comparison = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        comparison
            .origins
            .get(comparison.active)
            .and_then(Option::as_ref)
            .map_or_else(
                || "Unsaved sound".into(),
                |origin| {
                    format!(
                        "{}{}",
                        origin.name,
                        if origin.effective.unwrap_or(origin.baseline) == self.parameters.sound() {
                            ""
                        } else {
                            " *"
                        }
                    )
                },
            )
    }

    /// Applies file completions only to their captured restore generation and slot.
    /// Failures and listings do not depend on the project, so they are shown even after it changed.
    /// A load also needs a sound without local edits since it began, while host automation never rejects it.
    /// A saved preset becomes the baseline of its slot, so any later change shows it as modified.
    pub(super) fn poll_presets(&mut self) {
        if !self.binding.is_open() {
            return;
        }
        let Some(completion) = self.presets.poll() else {
            return;
        };
        let comparison = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        let stale = completion.generation != self.parameters.restore_generation()
            || completion.epoch != self.presets.epoch
            || completion.slot != comparison.active;
        match completion.result {
            Err(error) => self.presets.error = Some(error),
            Ok(presets::Outcome::Listed(entries)) => {
                self.presets.entries = entries;
                self.presets.error = None;
            }
            Ok(_) if stale => {
                self.presets.error =
                    Some("The project or comparison changed while the preset operation completed".into());
            }
            Ok(presets::Outcome::Loaded(preset)) => {
                let revision = self.parameters.with_editing(|editing, _| editing.local_revision());
                if completion.local_revision == revision {
                    self.recall_preset(preset);
                } else {
                    self.presets.error =
                        Some("The sound was edited while the preset was being read. Select it again".into());
                }
            }
            Ok(presets::Outcome::Saved(preset)) => {
                self.parameters.with_editing(|editing, snapshot| {
                    editing.begin();
                    editing.select_preset(
                        plugin_shared_framework::PresetOrigin {
                            id: preset.id.clone(),
                            name: preset.name.clone(),
                            baseline: preset.sound,
                            effective: None,
                        },
                        snapshot,
                    );
                    editing.end(snapshot);
                });
                self.presets.name.clone_from(&preset.name);
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.binding.mark_dirty();
                if self.binding.is_open() && completion.generation == self.parameters.restore_generation() {
                    self.start_preset(presets::Action::Refresh);
                }
            }
            Ok(presets::Outcome::Renamed(preset)) => {
                self.parameters.with_editing(|editing, snapshot| {
                    editing.begin();
                    editing.rename_origin(&preset.id, preset.name.clone(), snapshot);
                    editing.end(snapshot);
                });
                self.presets.name.clone_from(&preset.name);
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.binding.mark_dirty();
                if self.binding.is_open() && completion.generation == self.parameters.restore_generation() {
                    self.start_preset(presets::Action::Refresh);
                }
            }
            Ok(presets::Outcome::Reconnected(preset)) => {
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.presets.error = None;
            }
            Ok(presets::Outcome::Deleted) => {
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = None;
                self.start_preset(presets::Action::Refresh);
            }
            Ok(presets::Outcome::Imported) => self.start_preset(presets::Action::Refresh),
            Ok(presets::Outcome::Exported) => self.presets.error = None,
        }
    }

    /// Adapts plot commands to authoritative writes, local history, and balanced host gesture boundaries.
    pub(super) fn update_plot(&mut self, event: plot_overlay::PlotEvent) {
        match event {
            PlotEvent::Begin(index) => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.begin_pointer_gesture(*CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index"));
            }
            PlotEvent::Change(index, frequency) => {
                let id = *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index");
                self.change_parameter(
                    id,
                    parameter_spec(id).expect("crossover").plain_to_normalized(frequency),
                );
            }
            PlotEvent::HoverBand(band) => self.plot_band = band,
            PlotEvent::Reset(index) => {
                let id = *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index");
                if self.prepare_command().is_none() {
                    return;
                }
                self.change_parameter(id, parameter_spec(id).expect("crossover").default_normalized);
                self.end_gesture();
            }
            PlotEvent::BeginBand(band) => self.begin_band_gesture(band),
            PlotEvent::ChangeBand(frequencies) => {
                if let Some(gesture) = &self.plot_gesture {
                    for id in &gesture.ids {
                        let index = (*id - 1) as usize;
                        self.write(
                            *id,
                            parameter_spec(*id)
                                .expect("crossover")
                                .plain_to_normalized(*frequencies.get(index).expect("fixed crossover index")),
                            gesture.generation,
                        );
                    }
                }
            }
            PlotEvent::BeginGain(band, mid) => {
                if self.prepare_command().is_none() {
                    return;
                }
                let id = band_parameter_id(band, usize::from(!mid)).expect("band gain");
                let baseline = self.plain(id);
                self.begin_pointer_gesture(id);
                self.plot_gesture = Some(PlotGesture {
                    generation: self.parameters.restore_generation(),
                    ids: Vec::new(),
                    gains: Some((band, mid, baseline)),
                });
            }
            PlotEvent::ChangeGain(band, mid, delta) => {
                if let Some(gesture) = &self.plot_gesture
                    && gesture.generation == self.parameters.restore_generation()
                    && let Some((captured_band, captured_mid, baseline)) = gesture.gains
                    && band == captured_band
                    && mid == captured_mid
                {
                    let id = band_parameter_id(band, usize::from(!mid)).expect("band gain");
                    self.change_parameter(
                        id,
                        parameter_spec(id).expect("gain").plain_to_normalized(baseline + delta),
                    );
                }
            }
            PlotEvent::End => {
                self.input_held = false;
                self.end_gesture();
            }
        }
    }

    /// Replays only touched values, without coupling linked controls or recording automation as local edits.
    pub(super) fn replay_history(&mut self, undo: bool) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        let command = self
            .parameters
            .with_editing(|editing, snapshot| editing.begin_replay(undo, snapshot));
        if let Some(command) = command {
            let targets = command
                .changes
                .into_iter()
                .map(|change| (change.id, change.target(undo)))
                .collect::<Vec<_>>();
            let success = self.recall_values(&targets, generation, false);
            if generation == self.parameters.restore_generation() {
                self.parameters
                    .with_editing(|editing, snapshot| editing.complete_replay(undo, snapshot, success));
            }
            if !success {
                self.presets.error = Some("The host did not accept the complete history command. Some sound values may have changed. Retry Undo or Redo".into());
            }
            self.presets.invalidate();
            if self.binding.is_open() && generation == self.parameters.restore_generation() {
                self.binding.mark_dirty();
            }
        }
    }

    /// Switching captures outgoing headless automation and recalls sound only as one chronological command.
    pub(super) fn switch_comparison(&mut self, slot: usize) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        self.presets.invalidate();
        let target = self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.switch(slot, snapshot)
        });
        let success = target.is_none_or(|sound| {
            self.recall_values(
                &crate::params::SOUND_SCHEMA.sound_parameters(&sound).collect::<Vec<_>>(),
                generation,
                true,
            )
        });
        if success && target.is_some() && generation == self.parameters.restore_generation() {
            self.parameters.with_editing(|editing, snapshot| {
                let current = crate::params::SOUND_SCHEMA.sound(snapshot);
                let comparison = editing.comparison(snapshot);
                if let Some(origin) = comparison.origins.get(comparison.active).and_then(Option::as_ref)
                    && target == Some(origin.effective.unwrap_or(origin.baseline))
                {
                    editing.set_effective_origin(current);
                }
            });
        }
        self.parameters.with_editing(plugin_shared_framework::EditingState::end);
        if target.is_some() && self.binding.is_open() && generation == self.parameters.restore_generation() {
            self.binding.mark_dirty();
        }
    }

    /// Copy changes only the other slot's sound and is undoable even though live parameters stay unchanged.
    pub(super) fn copy_comparison(&mut self) {
        if self.prepare_command().is_none() {
            return;
        }
        self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.copy(snapshot);
            editing.end(snapshot);
        });
        self.binding.mark_dirty();
    }

    /// Captures command identity before resolving drafts or gestures,
    /// which can synchronously restore or close the editor.
    fn prepare_command(&mut self) -> Option<u64> {
        let generation = self.parameters.restore_generation();
        if !self.binding.is_open() {
            return None;
        }
        self.finish_numeric();
        if !self.binding.is_open() || generation != self.parameters.restore_generation() {
            return None;
        }
        self.end_gesture();
        (self.binding.is_open() && generation == self.parameters.restore_generation()).then_some(generation)
    }

    /// Captures file-operation inputs on the UI thread and moves only detached values to the worker.
    fn start_preset(&mut self, action: presets::Action) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        let (comparison, local_revision) = self
            .parameters
            .with_editing(|editing, snapshot| (editing.comparison(snapshot), editing.local_revision()));
        let identity = comparison
            .origins
            .get(comparison.active)
            .and_then(Option::as_ref)
            .map(|origin| origin.id.clone());
        if !matches!(
            action,
            presets::Action::Refresh
                | presets::Action::Load
                | presets::Action::SaveAs
                | presets::Action::Import
                | presets::Action::Reconnect
        ) && self
            .presets
            .bound
            .get(comparison.active)
            .and_then(Option::as_ref)
            .is_some_and(|preset| Some(&preset.id) != identity.as_ref())
        {
            self.presets.error =
                Some("The comparison's selected preset changed. Reconnect before modifying the library".into());
            return;
        }
        self.presets.start(
            action,
            presets::Request {
                generation,
                slot: comparison.active,
                local_revision,
                sound: self.parameters.sound(),
                identity,
            },
        );
    }

    /// Recall validates the selected complete sound without affecting audition switches or display choices.
    fn load_preset(&mut self, index: usize) {
        if self.prepare_command().is_none() {
            return;
        }
        let Some(preset) = self.presets.entries.get(index).cloned() else {
            return;
        };
        let active = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot))
            .active;
        *self.presets.bound.get_mut(active).expect("active slot") = Some(preset);
        self.start_preset(presets::Action::Load);
    }

    /// Applies an independently reread accepted library revision through normal sound transactions.
    fn recall_preset(&mut self, preset: plugin_shared_framework::UserPreset) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.select_preset(
                plugin_shared_framework::PresetOrigin {
                    id: preset.id.clone(),
                    name: preset.name.clone(),
                    baseline: preset.sound,
                    effective: None,
                },
                snapshot,
            );
        });
        let success = self.recall_values(
            &crate::params::SOUND_SCHEMA
                .sound_parameters(&preset.sound)
                .collect::<Vec<_>>(),
            generation,
            true,
        );
        if success && generation == self.parameters.restore_generation() {
            self.parameters.with_editing(|editing, snapshot| {
                editing.set_effective_origin(crate::params::SOUND_SCHEMA.sound(snapshot));
            });
        }
        self.parameters.with_editing(plugin_shared_framework::EditingState::end);
        if generation == self.parameters.restore_generation() && self.binding.is_open() {
            let active = self
                .parameters
                .with_editing(|editing, snapshot| editing.comparison(snapshot))
                .active;
            self.presets.name.clone_from(&preset.name);
            *self.presets.bound.get_mut(active).expect("active slot") = Some(preset);
            self.binding.mark_dirty();
        }
    }

    /// Captures exactly the crossovers surrounding a dragged band before opening host edits.
    fn begin_band_gesture(&mut self, band: usize) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        let ids = (0..3)
            .filter(|index| *index == band || *index + 1 == band)
            .map(|index| *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index"))
            .collect::<Vec<_>>();
        self.parameters.with_editing(|editing, _| editing.begin());
        let mut opened = Vec::new();
        for id in ids {
            self.binding.begin_edit(id);
            opened.push(id);
            if !self.binding.is_open() || generation != self.parameters.restore_generation() {
                break;
            }
        }
        self.plot_gesture = Some(PlotGesture {
            generation,
            ids: opened,
            gains: None,
        });
        self.input_held = true;
    }

    /// Sends independently balanced host gestures and stops stale work after every potentially reentrant callback.
    fn recall_values(&self, targets: &[(u32, f64)], generation: u64, record: bool) -> bool {
        for &(id, value) in targets {
            if !self.binding.is_open() || generation != self.parameters.restore_generation() {
                return false;
            }
            if self
                .parameters
                .get(id)
                .is_some_and(|current| current.to_bits() == value.to_bits())
            {
                continue;
            }
            self.binding.begin_edit(id);
            let accepted = if self.binding.is_open() && generation == self.parameters.restore_generation() {
                if record && let Some(before) = self.parameters.get(id) {
                    self.parameters.with_editing(|editing, _| editing.touch(id, before));
                }
                self.binding.publish_value(&self.parameters, id, value)
            } else {
                false
            };
            self.binding.end_edit(id);
            if !accepted || !self.binding.is_open() || generation != self.parameters.restore_generation() {
                return false;
            }
        }
        self.binding.is_open() && generation == self.parameters.restore_generation()
    }
}
