//! Writes pictures of the editor in its main layouts, for looking at a design by eye.
//!
//! Set `EDITOR_SNAPSHOTS` to a directory outside the repository
//! and run the ignored test with `cargo test -p image-control-plugin-rs --lib editor::snapshots -- --ignored`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::key::Named;
use iced::{Event, Point, Rectangle, Size, keyboard};
use iced_baseview as iced;
use image_control_dsp::{Imager, PositionProfile};
use plugin_shared_ui::menu::MenuOpening;
use plugin_shared_ui::snapshot::SnapshotRenderer;
use plugin_shared_ui::theme_preference::EditorTheme;

use super::menus::MenuTarget;
use super::{EDITOR_SIZE, EditorState, MIN_EDITOR_SIZE, Message};
use crate::params::{GAIN_PARAMETER, Parameters};
use crate::spectrogram::Spectrogram;

/// Named layout with the messages that lead to it.
struct Scene {
    /// File name of the picture without the theme.
    name: &'static str,
    /// Logical size for both layout and rendering.
    size: Size,
    /// Messages from the default editor to the layout.
    messages: Vec<Message>,
    /// Keys pressed in the shown layout.
    keys: Vec<Named>,
}

/// Host without any callbacks.
struct NoHost;

impl super::EditorBinding for NoHost {
    fn begin_edit(&self, _: u32) {}
    fn set_value(&self, _: u32, _: f64) {}
    fn end_edit(&self, _: u32) {}
    fn request_resize(&self, _: u32, _: u32) -> bool {
        true
    }
}

/// Returns the message that opens the menu of an element at a point.
const fn open_menu(target: MenuTarget, point: Point) -> Message {
    let opening = MenuOpening {
        anchor: point,
        press: Some(point),
        bounds: Rectangle::new(Point::new(8.0, 44.0), Size::new(900.0, 280.0)),
    };
    Message::OpenMenu(target, opening)
}

/// Returns the layouts to picture.
fn scenes() -> Vec<Scene> {
    let default = Size::new(EDITOR_SIZE.0, EDITOR_SIZE.1);
    let minimum = Size::new(MIN_EDITOR_SIZE.0, MIN_EDITOR_SIZE.1);
    let scene = |name, messages: &[Message]| Scene {
        name,
        size: default,
        messages: messages.to_vec(),
        keys: Vec::new(),
    };
    vec![
        scene("default", &[]),
        Scene {
            size: minimum,
            ..scene("minimum", &[])
        },
        Scene {
            size: minimum,
            ..scene("compact-minimum", &[Message::CompactBands])
        },
        scene(
            "panel",
            &[Message::FullBandPanel, Message::History, Message::PositionProfile],
        ),
        scene("compact", &[Message::CompactBands, Message::MaximizeSpectrogram]),
        scene(
            "hidden",
            &[Message::HideSpectrogram, Message::Correlation, Message::Toolbar],
        ),
        scene("settings", &[Message::Settings]),
        scene("shortcuts", &[Message::Shortcuts]),
        Scene {
            name: "menu",
            size: default,
            messages: vec![open_menu(MenuTarget::Spectrogram, Point::new(200.0, 120.0))],
            keys: vec![Named::ArrowUp, Named::ArrowUp, Named::ArrowRight],
        },
        scene(
            "slider-menu",
            &[open_menu(MenuTarget::Slider(GAIN_PARAMETER), Point::new(990.0, 20.0))],
        ),
    ]
}

/// Writes every layout in both themes.
#[test]
#[ignore = "writes pictures for looking at the design and needs a GPU"]
fn write_editor_snapshots() {
    let directory = PathBuf::from(std::env::var_os("EDITOR_SNAPSHOTS").expect("EDITOR_SNAPSHOTS names a directory"));
    std::fs::create_dir_all(&directory).expect("directory of the pictures");
    let mut renderer = SnapshotRenderer::new().expect("GPU adapter");
    for scene in scenes() {
        for theme in [EditorTheme::Dark, EditorTheme::Light] {
            let mut imager = Imager::new();
            let mut state = EditorState::for_host_test(
                Arc::new(Parameters::default()),
                imager.shared(),
                std::rc::Rc::new(NoHost),
            );
            state.spectrogram = Ok(play_noise(&mut imager, &state));
            state.theme.select(theme).expect("theme without storage");
            for message in &scene.messages {
                let _ = state.update(message.clone());
            }
            let keys: Vec<Event> = scene.keys.iter().map(|&key| key_press(key)).collect();
            let picture = renderer.draw(state.view_at(scene.size), &theme.iced_theme(), scene.size, 1.0, &keys);
            let path = directory.join(format!("{}-{theme:?}.png", scene.name).to_lowercase());
            let [width, height] = picture.size;
            image::save_buffer(path, &picture.pixels, width, height, image::ColorType::Rgba8).expect("picture");
        }
    }
}

/// Plays a second of noise that leans to the left, and waits until its analysis reaches the editor.
fn play_noise(imager: &mut Imager, state: &EditorState) -> Spectrogram {
    assert!(imager.prepare(48_000.0));
    let spectrogram = Spectrogram::new(Arc::clone(&state.shared)).expect("analysis worker");
    spectrogram.set_position_profile_enabled(true);
    let mut noise = 0x9e37_79b9_u32;
    let mut sample = || {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        noise as f32 / u32::MAX as f32 - 0.5
    };
    for _ in 0..24 {
        imager.begin_block();
        for _ in 0..2048 {
            let (center, side) = (sample(), sample());
            let _ = imager.process_frame([center.mul_add(0.5, side * 0.3), center * 0.35]);
        }
        spectrogram.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    // The worker publishes the profile once it has caught up with the noise.
    let deadline = Instant::now() + Duration::from_secs(5);
    while spectrogram.position_profile() == PositionProfile::EMPTY && Instant::now() < deadline {
        spectrogram.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    spectrogram
}

/// Returns a press of a named key.
fn key_press(named: Named) -> Event {
    let key = keyboard::Key::Named(named);
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    })
}
