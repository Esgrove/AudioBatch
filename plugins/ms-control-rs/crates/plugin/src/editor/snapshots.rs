//! Writes pictures of the editor in its main layouts, for looking at a design by eye.
//!
//! Set `EDITOR_SNAPSHOTS` to a directory outside the repository
//! and run the ignored test with `cargo test -p ms-control-plugin-rs --lib editor::snapshots -- --ignored`.

use std::path::PathBuf;

use iced::Size;
use iced_baseview as iced;
use ms_control_dsp::{StripLayout, StripOffsets};
use plugin_shared_ui::snapshot::SnapshotRenderer;
use plugin_shared_ui::theme_preference::EditorTheme;

use super::Message;
use super::scope::ScopeMessage;
use super::scope::options::ScopeChange;
use super::tests::Fixture;
use crate::editor_preferences::ScopeLayout;
use crate::params::{
    BAND_COUNT_PARAMETER, BYPASS_PARAMETER, DELTA_PARAMETER, PAN_PARAMETER, Parameters, WIDTH_PARAMETER,
};

/// Sample rate of the played noise in hertz.
const SAMPLE_RATE: f64 = 48_000.0;
/// Frames of a block of the played noise.
const BLOCK_FRAMES: usize = 512;

/// States to picture.
const SCENES: &[Scene] = &[
    Scene {
        name: "two-bands",
        prepare: |editor| editor.automate(BAND_COUNT_PARAMETER, 0.0),
    },
    Scene {
        name: "three-bands",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 1.0);
            editor.automate(WIDTH_PARAMETER, 0.7);
            editor.automate(PAN_PARAMETER, -20.0);
            editor.automate(DELTA_PARAMETER, 1.0);
            editor.automate(BYPASS_PARAMETER, 1.0);
        },
    },
    Scene {
        name: "four-bands-wide",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 2.0);
            editor.resize(1200.0);
        },
    },
    Scene {
        name: "mono",
        prepare: |editor| {
            editor.processor.set_layout(StripLayout::Mono);
            editor.send(Message::Refresh);
        },
    },
    Scene {
        name: "settings",
        prepare: |editor| editor.send(Message::Settings),
    },
    Scene {
        name: "scope",
        prepare: |editor| editor.change(ScopeChange::Shown(true)),
    },
    Scene {
        name: "scope-grid",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 0.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Layout(ScopeLayout::Grid));
            editor.scope(ScopeMessage::Select(2));
        },
    },
    Scene {
        name: "scope-displays",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.scope(ScopeMessage::ListDisplays);
        },
    },
];

/// Named state of the editor.
struct Scene {
    /// File name of the picture without the theme.
    name: &'static str,
    /// Leads from the default editor to the state.
    prepare: fn(&mut Fixture),
}

/// Writes every state in both themes.
#[test]
#[ignore = "writes pictures for looking at the design and needs a GPU"]
fn write_editor_snapshots() {
    let directory = PathBuf::from(std::env::var_os("EDITOR_SNAPSHOTS").expect("EDITOR_SNAPSHOTS names a directory"));
    std::fs::create_dir_all(&directory).expect("directory of the pictures");
    let mut renderer = SnapshotRenderer::new().expect("GPU adapter");
    for scene in SCENES {
        for theme in [EditorTheme::Dark, EditorTheme::Light] {
            let mut editor = Fixture::new(Parameters::new());
            editor
                .processor
                .prepare(SAMPLE_RATE, StripLayout::Stereo)
                .expect("sample rate of the noise");
            editor.state.theme.select(theme).expect("theme without storage");
            editor.state.shared.set_metering_enabled(true);
            (scene.prepare)(&mut editor);
            play_noise(&mut editor);
            let [width, height] = editor.window();
            let size = Size::new(width as f32, height as f32);
            let picture = renderer.draw(editor.state.view(), &theme.iced_theme(), size, 1.0, &[]);
            let path = directory.join(format!("{}-{theme:?}.png", scene.name).to_lowercase());
            let [width, height] = picture.size;
            image::save_buffer(path, &picture.pixels, width, height, image::ColorType::Rgba8).expect("picture");
        }
    }
}

/// Plays a second of noise that leans to the left and carries some Side.
fn play_noise(editor: &mut Fixture) {
    let mut noise = 0x9e37_79b9_u32;
    let mut sample = || {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        noise as f32 / u32::MAX as f32 - 0.5
    };
    for _ in 0..94 {
        editor.state.parameters.publish(&editor.state.shared);
        editor.processor.begin_block(&StripOffsets::default());
        for _ in 0..BLOCK_FRAMES {
            let (center, side) = (sample(), sample());
            let _ = editor
                .processor
                .process_frame([center.mul_add(0.5, side * 0.3), center * 0.35]);
        }
    }
}
