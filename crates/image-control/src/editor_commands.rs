//! Display, layout, and plot command routing for the retained editor.

use super::plot_overlay::PlotEvent;
use super::{EditorState, Message, PlotGain, layout, plot_overlay};
use crate::params::{CROSSOVER_PARAMETERS, band_parameter_id, parameter_spec};

impl EditorState {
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
            Message::ProfileRange(decibels) => display.profile_range_db = decibels,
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
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.maximize_spectrogram = !self.maximize_spectrogram;
            }
            Message::PositionProfile => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.show_position_profile(!self.position_profile_shown);
            }
            Message::StopAnalysis => {
                self.analysis_stopped = !self.analysis_stopped;
                self.shared
                    .set_analysis_enabled(!self.analysis_stopped && !self.spectrogram_hidden);
            }
            Message::Shortcuts => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.sound.settings_shown = true;
                self.shortcuts_shown = !self.shortcuts_shown;
            }
            Message::CompactBands => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.divider_drag = None;
                self.compact_bands = !self.compact_bands;
            }
            Message::CloseSettings => {
                if self.sound.presets.shown {
                    self.sound.presets.shown = false;
                    self.sound.presets.confirmation = None;
                } else if self.shortcuts_shown {
                    self.shortcuts_shown = false;
                } else {
                    self.sound.settings_shown = false;
                }
            }
            Message::Toolbar => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.toolbar_shown = !self.toolbar_shown;
            }
            Message::Correlation => {
                self.correlation_shown = !self.correlation_shown;
                self.shared.set_correlation_enabled(self.metering_shown());
            }
            Message::FullBandPanel => self.toggle_full_band_panel(self.size()),
            Message::FullBandHistory => self.full_band_history_shown = !self.full_band_history_shown,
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
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.sound.settings_shown = !self.sound.settings_shown;
            }
            Message::UserGuide => {
                self.guide_error = crate::USER_GUIDE.open().err();
                if self.guide_error.is_some() {
                    // Settings shows the message below its User guide button.
                    self.shortcuts_shown = false;
                    self.sound.settings_shown = true;
                }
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
            self.sound.finish_numeric();
            self.sound.end_gesture();
        } else {
            let minimum = layout::minimum_width(true);
            if size.width < minimum && !self.binding.request_resize(minimum as u32, size.height as u32) {
                return;
            }
        }
        self.full_band_open = !self.full_band_open;
        self.shared.set_correlation_enabled(self.metering_shown());
    }

    /// Adapts plot commands to authoritative writes, local history, and balanced host gesture boundaries.
    pub(super) fn update_plot(&mut self, event: plot_overlay::PlotEvent) {
        match event {
            PlotEvent::Begin(index) => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.sound
                    .begin_pointer_gesture(*CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index"));
            }
            PlotEvent::Change(index, frequency) => {
                let id = *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index");
                self.sound.change_parameter(
                    id,
                    parameter_spec(id).expect("crossover").plain_to_normalized(frequency),
                );
            }
            PlotEvent::HoverBand(band) => self.plot_band = band,
            PlotEvent::Reset(index) => {
                let id = *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index");
                if self.sound.prepare_command().is_none() {
                    return;
                }
                self.sound
                    .change_parameter(id, parameter_spec(id).expect("crossover").default_normalized);
                self.sound.end_gesture();
            }
            PlotEvent::BeginBand(band) => {
                // A band drag moves exactly the crossovers around the band.
                let crossovers = (0..3)
                    .filter(|index| *index == band || *index + 1 == band)
                    .map(|index| *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover index"));
                self.sound.begin_group(crossovers);
            }
            PlotEvent::ChangeBand(frequencies) => self.sound.change_group(|id| {
                let index = CROSSOVER_PARAMETERS
                    .iter()
                    .position(|candidate| *candidate == id)
                    .expect("crossover id");
                parameter_spec(id)
                    .expect("crossover")
                    .plain_to_normalized(*frequencies.get(index).expect("fixed crossover index"))
            }),
            PlotEvent::BeginGain(band, mid) => {
                if self.sound.prepare_command().is_none() {
                    return;
                }
                let id = band_parameter_id(band, usize::from(!mid)).expect("band gain");
                let baseline = self.sound.plain(id);
                self.sound.begin_pointer_gesture(id);
                self.plot_gain = Some(PlotGain {
                    generation: self.parameters.restore_generation(),
                    id,
                    baseline,
                });
            }
            PlotEvent::ChangeGain(band, mid, delta) => {
                let id = band_parameter_id(band, usize::from(!mid)).expect("band gain");
                if let Some(gain) = self.plot_gain.as_ref().filter(|gain| {
                    gain.id == id
                        && gain.generation == self.parameters.restore_generation()
                        && self.sound.edited_parameter() == Some(id)
                }) {
                    let value = parameter_spec(id)
                        .expect("gain")
                        .plain_to_normalized(gain.baseline + delta);
                    self.sound.change_parameter(id, value);
                }
            }
            PlotEvent::End => self.sound.interrupt(),
        }
    }
}
