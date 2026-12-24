//! Display choices, layouts, meters, and Settings of the editor, and what each of them saves.

use iced::Theme;
use iced::widget::Space;
use plugin_shared_framework::{EditorScale, MeterRange};
use plugin_shared_ui::controls::{Chrome, Symbol, control_input};
use plugin_shared_ui::meters::{CorrelationSource, PeakMeterWidget, PeakSignal};
use plugin_shared_ui::test_support::{EventRenderer, missing_from_guide};
use plugin_shared_ui::theme_preference::EditorTheme;

// The radio row test needs debug assertions, so release test builds leave `radio_row` unused.
#[cfg(debug_assertions)]
use plugin_shared_ui::controls::radio_row;

use super::choices::{display_choices, display_toggles};
use super::controls::BandCorrelation;
use super::tests::{RecordingBinding, RejectingBinding, drive_chrome, editor};
use super::*;
use crate::params::GAIN_PARAMETER;

#[test]
fn real_preference_buttons_select_shared_state_without_sound_gestures() {
    let (mut state, binding) = editor();
    let before = serde_json::to_vec(&state.parameters.snapshot()).expect("sound");
    for message in [
        Message::Tap(AnalysisTap::Pre),
        Message::Settings,
        Message::Colour(ColourMode::Phase),
    ] {
        let content: iced::core::Element<'_, Message, Theme, EventRenderer> = Space::new().into();
        let mut element: iced::core::Element<'_, Message, Theme, EventRenderer> =
            control_input(content, 80.0, Some(message), false, theme::ColorRole::Accent).into();
        let mut tree = iced::advanced::widget::Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &EventRenderer,
            &iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(80.0, 24.0)),
        );
        let bounds = iced::Rectangle::with_size(iced::Size::new(80.0, 24.0));
        for event in [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
        ] {
            let mut messages = Vec::new();
            element.as_widget_mut().update(
                &mut tree,
                &event,
                iced::advanced::Layout::new(&node),
                iced::mouse::Cursor::Available(iced::Point::new(40.0, 12.0)),
                &EventRenderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
                &bounds,
            );
            for message in messages {
                let _ = state.update(message);
            }
        }
    }
    assert_eq!(state.shared.analysis_tap(), AnalysisTap::Pre);
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Phase);
    assert!(state.sound.settings_shown);
    assert!(binding.events.borrow().is_empty());
    assert_eq!(serde_json::to_vec(&state.parameters.snapshot()).expect("sound"), before);
    assert!(
        state
            .shared
            .set_display_preferences(image_control_dsp::DisplayPreferences::default())
    );
    state.shared.set_analysis_tap(AnalysisTap::Post);
    let _ = state.update(Message::Refresh);
    assert_eq!(state.shared.analysis_tap(), AnalysisTap::Post);
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Frequency);
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// Clicks each option of a real settings radio row, laid out without measured text,
/// and returns the messages the clicks produce, in option order.
fn click_radio_options(element: &mut iced::core::Element<'_, Message, Theme, ()>, options: usize) -> Vec<Message> {
    let size = iced::Size::new(366.0, 28.0);
    let mut tree = iced::advanced::widget::Tree::new(&*element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &(),
        &iced::advanced::layout::Limits::new(iced::Size::ZERO, size),
    );
    let mut messages = Vec::new();
    // Without measured text each option is its 16-pixel indicator, the 6-pixel text gap, and the 16-pixel option gap.
    for option in 0..options {
        let x = (option as f32).mul_add(38.0, 112.0 + 8.0);
        let mut clicked = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Available(Point::new(x, 14.0)),
            &(),
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut clicked),
            &iced::Rectangle::with_size(size),
        );
        assert_eq!(clicked.len(), 1, "option {option} sends one selection");
        messages.extend(clicked);
    }
    messages
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// Every option of a settings radio row selects its own value, and the selected option stays selected when clicked.
#[test]
fn settings_radio_options_select_their_values_and_keep_the_selection() {
    let (mut state, binding) = editor();
    let before = serde_json::to_vec(&state.parameters.snapshot()).expect("sound");
    let mut colour = radio_row(display_choices(state.shared.display_preferences()).colour, None);
    let messages = click_radio_options(&mut colour, 2);
    assert!(matches!(
        messages.as_slice(),
        [
            Message::Colour(ColourMode::Frequency),
            Message::Colour(ColourMode::Phase)
        ]
    ));
    for message in messages.into_iter().rev() {
        let _ = state.update(message);
    }
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Frequency);

    let traces = image_control_dsp::HistoryTraces::ALL;
    let mut shows = radio_row(display_choices(state.shared.display_preferences()).history_traces, None);
    for message in click_radio_options(&mut shows, traces.len()) {
        let Message::HistoryTraces(choice) = message else {
            panic!("History shows sends its choice");
        };
        let _ = state.update(Message::HistoryTraces(choice));
        assert_eq!(state.shared.display_preferences().history_traces, choice);
    }

    for (choice, read) in [
        (
            (|choices| choices.frequency_scale) as fn(super::choices::DisplayChoices) -> _,
            (|display| display.mel_scale) as fn(image_control_dsp::DisplayPreferences) -> bool,
        ),
        (|choices| choices.rendering, |display| display.solid_rendering),
    ] {
        let mut row = radio_row(choice(display_choices(state.shared.display_preferences())), None);
        for message in click_radio_options(&mut row, 2) {
            let _ = state.update(message);
        }
        assert!(read(state.shared.display_preferences()));
        // Clicking the selected option again keeps it selected.
        for message in click_radio_options(&mut row, 2).into_iter().skip(1) {
            let _ = state.update(message);
        }
        assert!(read(state.shared.display_preferences()));
    }
    assert!(binding.events.borrow().is_empty());
    assert_eq!(serde_json::to_vec(&state.parameters.snapshot()).expect("sound"), before);
}

#[test]
fn maximized_plot_persists_without_changing_sound_or_analysis() {
    let (mut state, binding) = editor();
    let before = state.parameters.snapshot();
    let source = state.shared.analysis_generation();
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(state.maximize_spectrogram);
    assert!(state.parameters.layout.preferences().maximize_spectrogram);
    assert_eq!(
        serde_json::to_vec(&state.parameters.snapshot()).expect("sound"),
        serde_json::to_vec(&before).expect("sound")
    );
    assert_eq!(state.shared.analysis_generation(), source);
    assert!(binding.events.borrow().is_empty());
    assert_eq!(binding.dirty_notifications.get(), 1);
    let _ = state.update(Message::Refresh);
    assert_eq!(binding.dirty_notifications.get(), 1);
    let parameters = Arc::clone(&state.parameters);
    let shared = Arc::clone(&state.shared);
    drop(state);
    let mut state = EditorState::for_host_test(parameters, shared, binding.clone());
    assert!(state.maximize_spectrogram);
    let _ = state.update(Message::ResetAppearance);
    assert!(state.parameters.layout.preferences().maximize_spectrogram);
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(!state.parameters.layout.preferences().maximize_spectrogram);
    assert_eq!(binding.dirty_notifications.get(), 2);
}

/// Geometry changes close every captured parameter exactly once and preserve the accepted numeric edit.
#[test]
fn maximize_resolves_numeric_drafts_and_balances_linked_and_band_gestures() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(state.sound.numeric_draft().is_none());
    assert!(!state.sound.is_editing());
    assert!((state.sound.plain(GAIN_PARAMETER) - 6.0).abs() < 0.000_001);
    for event in [
        plot_overlay::PlotEvent::BeginGain(0, true),
        plot_overlay::PlotEvent::BeginBand(1),
    ] {
        let _ = state.update(Message::Link(0, true));
        let _ = state.update(Message::Plot(event));
        assert!(state.sound.is_editing());
        let _ = state.update(Message::MaximizeSpectrogram);
        assert!(!state.sound.is_editing());
        let callbacks = binding.events.borrow();
        for id in [GAIN_PARAMETER, 1, 2, 4, 5] {
            assert_eq!(
                callbacks
                    .iter()
                    .filter(|(parameter, value, begin)| *parameter == id && value.is_none() && *begin)
                    .count(),
                callbacks
                    .iter()
                    .filter(|(parameter, value, begin)| *parameter == id && value.is_none() && !*begin)
                    .count()
            );
        }
    }
}

/// Reentrant host recall or removal during a gesture end cancels the pending layout operation.
#[test]
fn maximize_does_not_overwrite_reentrant_restore_or_continue_after_close() {
    for restore in [true, false] {
        let (mut state, binding) = editor();
        let _ = state.update(Message::Control(ControlMessage::Begin(GAIN_PARAMETER)));
        let dirty_notifications = binding.dirty_notifications.get();
        if restore {
            let parameters = Arc::clone(&state.parameters);
            *binding.on_end.borrow_mut() = Some(Box::new(move || {
                assert!(parameters.restore(crate::params::Snapshot::default()));
            }));
        } else {
            let captured = Rc::clone(&binding);
            *binding.on_end.borrow_mut() = Some(Box::new(move || captured.closed.set(true)));
        }
        let _ = state.update(Message::MaximizeSpectrogram);
        assert!(!state.maximize_spectrogram);
        assert!(!state.parameters.layout.preferences().maximize_spectrogram);
        assert_eq!(binding.dirty_notifications.get(), dirty_notifications);
        assert!(!state.sound.is_editing());
    }
}

/// Missing current-schema layout properties reset a live maximized editor to fixed defaults.
#[test]
fn maximize_follows_project_recall_and_missing_property_defaults() {
    let instance = plugin_shared_framework::Instance::<crate::plugin::ImageControl>::new();
    let mut state = EditorState::for_host_test(
        Arc::clone(&instance.parameters),
        Arc::clone(&instance.shared),
        Rc::new(RecordingBinding::default()),
    );
    let document = serde_json::json!({
        "version": crate::params::SOUND_SCHEMA.version(),
        "parameters": {},
        "layout": { "maximize_spectrogram": true }
    });
    let bytes = serde_json::to_vec(&document).expect("project");
    crate::state::restore_bytes(&instance, &bytes).expect("recall");
    let _ = state.update(Message::Refresh);
    assert!(state.maximize_spectrogram);
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version": crate::params::SOUND_SCHEMA.version(),
        "parameters": {},
        "layout": { "compact_bands": true }
    }))
    .expect("sparse project");
    crate::state::restore_bytes(&instance, &bytes).expect("recall");
    let _ = state.update(Message::Refresh);
    assert!(!state.maximize_spectrogram);
    assert!(state.compact_bands);
}

/// A timer cadence cannot manufacture frames, while equal frame deltas produce the same measured rate.
#[test]
fn frame_rate_samples_encoded_composites_and_expires_when_rendering_stops() {
    let (mut state, _) = editor();
    let started = state.frame_rate_started;
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 2, 60);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 2 + Duration::from_millis(499), 90);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    assert_eq!(state.measured_frames, 60);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 3, 90);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 4, 90);
    assert!(state.refresh_rate.abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 6, 0);
    assert!(state.refresh_rate.abs() < f32::EPSILON);
}

#[test]
#[expect(clippy::cast_precision_loss, reason = "Small whole sample indices")]
fn each_correlation_meter_reads_its_own_band_and_the_last_one_the_full_band() {
    let mut imager = image_control_dsp::Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_correlation_enabled(true);
    imager.begin_block();
    for sample in 0..16_384 {
        // Only the lowest band carries power.
        let value = (sample as f32 * 0.008).sin() * 0.25;
        let _ = imager.process_frame([value, -value]);
    }
    let source = |band| BandCorrelation {
        shared: Arc::clone(&shared),
        band,
    };
    let snapshot = shared.correlation_snapshot();
    for (band, expected) in snapshot
        .readings
        .into_iter()
        .chain([snapshot.full_band.correlation])
        .enumerate()
    {
        let publication = source(band).publication();
        assert_eq!(publication.correlation.to_bits(), expected.to_bits());
        assert_eq!(publication.revision, snapshot.revision);
        assert_eq!(publication.generation, snapshot.generation);
    }
    assert!((source(4).publication().correlation + 1.0).abs() < 1.0e-3);
    assert!(source(5).publication().correlation.is_nan());
    assert_eq!(source(0).expiry(), Duration::from_millis(250));
    assert!(source(1) == source(1) && source(1) != source(2));
    let other = BandCorrelation {
        shared: image_control_dsp::Imager::new().shared(),
        band: 1,
    };
    assert!(other != source(1));
}

/// Every switch that Settings shows flips the state it reads.
#[test]
fn the_display_toggles_flip_the_state_they_show() {
    let (mut state, _) = editor();
    let all = |state: &EditorState| {
        let toggles = display_toggles(state);
        [
            toggles.band_correlation,
            toggles.smooth_correlation,
            toggles.history,
            toggles.full_band_panel,
            toggles.full_band_history,
            toggles.maximize_spectrogram,
            toggles.hide_spectrogram,
            toggles.stop_analysis,
            toggles.frame_rate,
        ]
    };
    for index in 0..all(&state).len() {
        let before = all(&state)[index].clone();
        for expected in [!before.enabled, before.enabled] {
            let _ = state.update(before.message.clone());
            assert_eq!(all(&state)[index].enabled, expected, "{}", before.label);
        }
    }
}

/// The history lanes start hidden, persist their toggle, and keep the band meters requested while either display shows.
#[test]
fn history_toggle_persists_and_keeps_metering_while_either_display_shows() {
    let (mut state, binding) = editor();
    let parameters = Arc::clone(&state.parameters);
    assert!(!parameters.layout.preferences().history_shown);
    assert!(!state.history_shown);
    let _ = state.update(Message::History);
    assert!(state.history_shown);
    assert!(parameters.layout.preferences().history_shown);
    assert!(state.shared.correlation_enabled());
    // Hiding the correlation row keeps metering for the lanes, and hiding both stops it.
    let _ = state.update(Message::Correlation);
    assert!(!state.correlation_shown);
    assert!(state.shared.correlation_enabled());
    let _ = state.update(Message::History);
    assert!(!state.shared.correlation_enabled());
    let _ = state.update(Message::History);
    assert!(state.shared.correlation_enabled());
    assert!(binding.events.borrow().is_empty());
    let shared = Arc::clone(&state.shared);
    drop(state);
    shared.set_correlation_enabled(false);
    let state = EditorState::for_host_test(Arc::clone(&parameters), Arc::clone(&shared), binding);
    assert!(state.history_shown);
    assert!(!state.correlation_shown);
}

/// Settings changes the span and readings, the appearance reset restores 10 s and both readings,
/// and none of them touch sound or the layout preferences.
#[test]
fn history_span_and_traces_follow_settings_and_reset_with_the_appearance() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::HistorySeconds(60.0));
    let layout = state.parameters.layout.preferences();
    let _ = state.update(Message::HistoryTraces(image_control_dsp::HistoryTraces::Width));
    let display = state.shared.display_preferences();
    assert_eq!(display.history_seconds.to_bits(), 60.0_f32.to_bits());
    assert_eq!(display.history_traces, image_control_dsp::HistoryTraces::Width);
    // A span outside the choices is rejected and keeps the previous one.
    let _ = state.update(Message::HistorySeconds(15.0));
    assert_eq!(
        state.shared.display_preferences().history_seconds.to_bits(),
        60.0_f32.to_bits()
    );
    let _ = state.update(Message::ResetAppearance);
    let display = state.shared.display_preferences();
    assert_eq!(
        display.history_seconds.to_bits(),
        image_control_dsp::DEFAULT_HISTORY_SECONDS.to_bits()
    );
    assert_eq!(display.history_traces, image_control_dsp::HistoryTraces::Both);
    assert_eq!(state.parameters.layout.preferences(), layout);
    assert!(binding.events.borrow().is_empty());
}

/// Settings changes the range of the position profile, a range outside the choices keeps the previous one,
/// and the appearance reset restores 36 dB.
#[test]
fn the_profile_range_follows_settings_and_resets_with_the_appearance() {
    let (mut state, binding) = editor();
    let range = |state: &EditorState| state.shared.display_preferences().profile_range_db;
    assert!((range(&state) - 36.0).abs() < f32::EPSILON);
    let _ = state.update(Message::ProfileRange(60.0));
    assert!((range(&state) - 60.0).abs() < f32::EPSILON);
    let _ = state.update(Message::ProfileRange(40.0));
    assert!((range(&state) - 60.0).abs() < f32::EPSILON);
    let _ = state.update(Message::ResetAppearance);
    assert!((range(&state) - 36.0).abs() < f32::EPSILON);
    assert!(binding.events.borrow().is_empty());
}

/// Shown lanes take their row above the band controls and raise the smallest height a resize drag requests.
#[test]
fn shown_lanes_lay_out_their_row_and_raise_the_resize_minimum() {
    let (mut state, binding) = editor();
    assert_eq!(state.sections(state.size()).history.height, 0.0);
    let _ = state.update(Message::History);
    // The default editor is tall enough, so showing the lanes needs no resize.
    assert!(binding.resizes.borrow().is_empty());
    let sections = state.sections(state.size());
    assert_eq!(sections.history.height, layout::HISTORY_HEIGHT);
    assert_eq!(
        sections.history.y + sections.history.height + layout::CONTROLS_ACTION_HEIGHT,
        sections.bands.y
    );
    let _ = state.update(Message::ResizeStart(Point::new(992.0, 754.0)));
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(layout::MIN_SIZE.0, layout::minimum_height(true)))
    );
    let _ = state.update(Message::History);
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1))
    );
    assert!(binding.events.borrow().is_empty());
}

/// The panel persists closed by default, keeps metering while it is open, and survives reopening the editor.
#[test]
fn full_band_panel_toggle_persists_and_keeps_metering_while_open() {
    let (mut state, binding) = editor();
    let parameters = Arc::clone(&state.parameters);
    assert!(!parameters.layout.preferences().full_band_panel_shown);
    let _ = state.update(Message::Correlation);
    assert!(!state.shared.correlation_enabled());
    let rail = state.sections(state.size());
    assert_eq!(rail.full_band.width, layout::FULL_BAND_RAIL_WIDTH);
    let _ = state.update(Message::FullBandPanel);
    // The default editor is wide enough, so opening the panel needs no resize.
    assert!(binding.resizes.borrow().is_empty());
    assert!(state.full_band_open);
    assert!(parameters.layout.preferences().full_band_panel_shown);
    assert!(state.shared.correlation_enabled());
    let sections = state.sections(state.size());
    assert_eq!(sections.full_band.width, layout::FULL_BAND_PANEL_WIDTH);
    assert_eq!(sections.full_band.y, sections.plot.y);
    assert_eq!(
        sections.full_band.x + sections.full_band.width + layout::GAP,
        state.size().width
    );
    assert_eq!(
        sections.bands.x + sections.bands.width + layout::GAP,
        sections.full_band.x
    );
    assert_eq!(
        rail.bands.width - sections.bands.width,
        layout::FULL_BAND_PANEL_WIDTH - layout::FULL_BAND_RAIL_WIDTH
    );
    let shared = Arc::clone(&state.shared);
    drop(state);
    let state = EditorState::for_host_test(Arc::clone(&parameters), Arc::clone(&shared), binding);
    assert!(state.full_band_open);
    drop(state);
    let (mut state, _) = editor();
    let _ = state.update(Message::Correlation);
    let _ = state.update(Message::FullBandPanel);
    let _ = state.update(Message::FullBandPanel);
    assert!(!state.full_band_open);
    assert!(!state.shared.correlation_enabled());
    assert!(!state.parameters.layout.preferences().full_band_panel_shown);
}

/// Opening widens only a window narrower than the open minimum, and a refused resize keeps the rail.
/// The resize-drag clamp follows the open panel.
#[test]
fn opening_the_panel_widens_narrow_windows_and_keeps_the_rail_when_refused() {
    let narrow = Size::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1);
    let open_minimum = layout::MIN_SIZE.0 + layout::FULL_BAND_PANEL_WIDTH - layout::FULL_BAND_RAIL_WIDTH;
    assert_eq!(layout::minimum_width(true), open_minimum);
    assert_eq!(layout::minimum_width(false), layout::MIN_SIZE.0);
    let (mut state, binding) = editor();
    state.toggle_full_band_panel(narrow);
    assert_eq!(*binding.resizes.borrow(), [Size::new(open_minimum, narrow.height)]);
    assert!(state.full_band_open);
    // Collapsing keeps the wider window.
    state.toggle_full_band_panel(Size::new(open_minimum, narrow.height));
    assert_eq!(binding.resizes.borrow().len(), 1);
    assert!(!state.full_band_open);

    let parameters = Arc::new(Parameters::new());
    let rejecting = Rc::new(RejectingBinding::default());
    let mut state = EditorState::for_host_test(
        Arc::clone(&parameters),
        image_control_dsp::Imager::new().shared(),
        rejecting,
    );
    state.toggle_full_band_panel(narrow);
    state.remember_layout();
    assert!(!state.full_band_open);
    assert!(!parameters.layout.preferences().full_band_panel_shown);

    let (mut state, binding) = editor();
    let _ = state.update(Message::FullBandPanel);
    let _ = state.update(Message::ResizeStart(Point::new(992.0, 754.0)));
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(open_minimum, layout::MIN_SIZE.1))
    );
    // The open panel fits at the smallest window height.
    let sections = layout::Sections::with_visibility(
        Size::new(open_minimum, layout::MIN_SIZE.1),
        layout::Visibility {
            toolbar: true,
            correlation: true,
            history: true,
            full_band_open: true,
            ..layout::Visibility::default()
        },
        layout::MIN_BAND_HEIGHT,
    );
    assert!(sections.full_band.height >= layout::FULL_BAND_PANEL_MIN_HEIGHT);
}

/// The full-band sliders edit their parameters as single undo steps, and collapsing ends an unfinished drag.
#[test]
fn full_band_sliders_edit_in_undo_steps_and_collapsing_ends_their_drag() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::FullBandPanel);
    let width = crate::params::FULL_BAND_WIDTH_PARAMETER;
    let before = state.parameters.get(width).expect("full-band width");
    let _ = state.update(Message::Control(ControlMessage::Change(width, 0.75)));
    let _ = state.update(Message::Control(ControlMessage::Change(width, 0.8)));
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    assert_eq!(state.parameters.get(width), Some(0.8));
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(state.parameters.get(width).map(f64::to_bits), Some(before.to_bits()));
    let _ = state.update(Message::Control(ControlMessage::Redo));
    assert_eq!(state.parameters.get(width), Some(0.8));
    let mid = crate::params::FULL_BAND_MID_PARAMETER;
    let _ = state.update(Message::Control(ControlMessage::Change(mid, 0.25)));
    assert!(state.sound.is_editing());
    let _ = state.update(Message::FullBandPanel);
    assert!(!state.sound.is_editing());
    assert_eq!(binding.events.borrow().last(), Some(&(mid, None, false)));
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// A click on a real peak meter resets only its own held peak, and a click beside it changes nothing.
/// The real chevron opens the panel.
#[test]
fn real_peak_meter_click_resets_its_hold_and_the_chevron_opens_the_panel() {
    let mut imager = image_control_dsp::Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_peak_metering_enabled(true);
    imager.begin_block();
    for _ in 0..8192 {
        let _ = imager.process_frame([0.5, 0.25]);
    }
    imager.begin_block();
    let feed = Rc::new(RefCell::new(peak_feed(MeterRange::default(), Arc::clone(&shared))));
    feed.borrow_mut().advance(Instant::now());
    let bounds = layout::rect(10.0, 200.0, 240.0, 14.0);
    let mut element: iced::core::Element<'_, Message, Theme, ()> =
        PeakMeterWidget::new(Rc::clone(&feed), PeakSignal::Mid, true).into();
    let mut tree = iced::advanced::widget::Tree::new(&element);
    let node = iced::advanced::layout::Node::new(bounds.size()).move_to(bounds.position());
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let mut click = |point: Point| {
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &press,
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Available(point),
            &(),
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &iced::Rectangle::with_size(Size::new(4096.0, 4096.0)),
        );
        assert_eq!(messages.len(), 0);
    };
    let held = |signal| feed.borrow().meter(signal).held_peak();
    assert!(held(PeakSignal::Mid).is_some());
    click(Point::new(100.0, 190.0));
    assert!(held(PeakSignal::Mid).is_some());
    click(Point::new(100.0, 207.0));
    assert_eq!(held(PeakSignal::Mid), None);
    assert!(held(PeakSignal::Side).is_some());

    let (mut state, _) = editor();
    let chevron = layout::rect(968.0, 94.0, 22.0, 22.0);
    let cursor = iced::mouse::Cursor::Available(chevron.center());
    drive_chrome(
        &mut state,
        Chrome::new(
            Symbol::SideChevron(false),
            chevron.size(),
            Some(Message::FullBandPanel),
            false,
        ),
        chevron,
        &[
            (
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                cursor,
            ),
            (
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
                cursor,
            ),
        ],
    );
    assert!(state.full_band_open);
}

/// Selecting an end of the meter range reaches the meters and the saved layout once,
/// and a recall restores the saved range.
#[test]
fn the_meter_range_is_saved_and_follows_a_recall() {
    let (mut state, binding) = editor();
    let saved = |state: &EditorState| state.parameters.layout.preferences().meter_range;
    for _ in 0..2 {
        let _ = state.update(Message::Interface(InterfaceChange::MeterTop(-24)));
    }
    let expected = MeterRange::default().with_top(-24);
    assert_eq!(state.peaks.borrow().range(), expected);
    assert_eq!(saved(&state), expected);
    assert_eq!(binding.dirty_notifications.get(), 1);
    let _ = state.update(Message::Interface(InterfaceChange::MeterBottom(-24)));
    assert_eq!(saved(&state), expected.with_bottom(-24));
    let instance = plugin_shared_framework::Instance::<crate::plugin::ImageControl>::new();
    crate::state::restore_bytes(
        &instance,
        &serde_json::to_vec(
            &serde_json::json!({"version": 3, "parameters": {}, "layout": {"meter_range": {"top": 0}}}),
        )
        .expect("document"),
    )
    .expect("recall");
    let state = EditorState::for_host_test(Arc::clone(&instance.parameters), Arc::clone(&state.shared), binding);
    assert_eq!(state.peaks.borrow().range(), MeterRange::default().with_top(0));
}

/// The handle of the panel's history lane and its setting change one saved preference.
/// The readings go on, so showing the lane again draws the recent past.
#[test]
fn the_history_lane_of_the_panel_hides_and_returns() {
    let (mut state, _) = editor();
    let _ = state.update(Message::FullBandPanel);
    assert!(state.full_band_history_shown);
    let start = Instant::now();
    state.history.borrow_mut().advance(start);
    for shown in [false, true] {
        let _ = state.update(Message::FullBandHistory);
        assert_eq!(state.full_band_history_shown, shown);
        assert_eq!(state.parameters.layout.preferences().full_band_history_shown, shown);
        assert!(state.shared.correlation_enabled());
    }
}

/// Hiding the lanes forgets their readings, so showing them again starts a fresh history.
#[test]
fn hiding_the_lanes_clears_their_history() {
    let (mut state, _binding) = editor();
    let _ = state.update(Message::History);
    let start = Instant::now();
    state.history.borrow_mut().advance(start);
    state
        .history
        .borrow_mut()
        .advance(start + std::time::Duration::from_millis(100));
    assert!(state.history.borrow().history().now_seconds() > 0.0);
    let _ = state.update(Message::History);
    assert_eq!(
        state.history.borrow().history().now_seconds().to_bits(),
        0.0_f64.to_bits()
    );
}

/// Every editor that shares the preference shows a theme that one of them selects, without a host edit.
#[test]
fn a_selected_theme_reaches_every_editor_without_a_host_edit() {
    let (mut state, binding) = editor();
    let (mut other, _) = editor();
    other.theme = Arc::clone(&state.theme);
    // The first update stores the layout of the test editor.
    let _ = state.update(Message::Ignore);
    let dirty = binding.dirty_notifications.get();
    for theme in [EditorTheme::Light, EditorTheme::Dark] {
        let _ = state.update(Message::Interface(InterfaceChange::Theme(theme)));
        assert_eq!(state.theme.current(), theme);
        assert_eq!(other.theme.current().iced_theme(), theme.iced_theme());
        assert_eq!(
            theme::palette(&theme.iced_theme()),
            &match theme {
                EditorTheme::Dark => theme::DARK,
                EditorTheme::Light => theme::LIGHT,
            }
        );
    }
    assert!(binding.events.borrow().is_empty());
    assert_eq!(binding.dirty_notifications.get(), dirty);
}

/// A scale choice marks the project changed once and stays outside the sound and its history.
#[test]
fn the_editor_scale_is_a_project_setting_outside_the_sound() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Ignore);
    let dirty = binding.dirty_notifications.get();
    for _ in 0..2 {
        let _ = state.update(Message::Interface(InterfaceChange::Scale(EditorScale::Percent150)));
        assert_eq!(state.geometry.scale(), EditorScale::Percent150);
        assert_eq!(binding.dirty_notifications.get(), dirty + 1);
    }
    assert!(binding.events.borrow().is_empty());
    let _ = state.update(Message::Control(ControlMessage::Undo));
    let _ = state.update(Message::ResetAppearance);
    assert_eq!(state.geometry.scale(), EditorScale::Percent150);
}

/// The position profile is an editor choice: it is saved, follows a recall, and never enters the sound history.
#[test]
fn the_position_profile_is_a_saved_editor_choice() {
    let (mut state, binding) = editor();
    assert!(!state.position_profile_shown);
    let _ = state.update(Message::PositionProfile);
    assert!(state.position_profile_shown);
    assert!(state.parameters.layout.preferences().position_profile_shown);
    assert_eq!(binding.dirty_notifications.get(), 1);
    assert!(!state.parameters.with_editing(|editing, _| editing.can_undo()));
    let preferences = crate::editor_preferences::LayoutPreferences::default();
    assert!(state.parameters.layout.publish_preferences(preferences));
    assert!(state.parameters.restore(crate::params::Snapshot::default()));
    let _ = state.update(Message::Refresh);
    assert!(!state.position_profile_shown);
}
/// The user guide names every parameter and every setting, so a new one needs its description.
#[test]
fn the_user_guide_names_every_control() {
    let (state, _) = editor();
    let choices = display_choices(state.shared.display_preferences());
    let toggles = display_toggles(&state);
    let settings = [
        choices.colour.caption,
        choices.frequency_scale.caption,
        choices.rendering.caption,
        choices.history_span.caption,
        choices.history_traces.caption,
        choices.profile_range.caption,
        toggles.band_correlation.label,
        toggles.smooth_correlation.label,
        toggles.history.label,
        toggles.full_band_panel.label,
        toggles.full_band_history.label,
        toggles.maximize_spectrogram.label,
        toggles.position_profile.label,
        toggles.hide_spectrogram.label,
        toggles.stop_analysis.label,
        toggles.frame_rate.label,
    ];
    let parameters = crate::params::SOUND_SCHEMA.parameters.iter().map(|spec| spec.title);
    let missing = missing_from_guide(&crate::USER_GUIDE, parameters.chain(settings));
    assert!(missing.is_empty(), "{missing:?}");
}
