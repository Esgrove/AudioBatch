//! Writes pictures of the editor in its main layouts, for looking at a design by eye.
//!
//! Set `EDITOR_SNAPSHOTS` to a directory outside the repository
//! and run the ignored test with `cargo test -p ms-control-plugin-rs --lib editor::snapshots -- --ignored`.

use std::f32::consts::TAU;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::{Point, Rectangle};
use iced_baseview as iced;
use ms_control_dsp::scope::{ScopeColors, ScopeDisplay};
use ms_control_dsp::{StripLayout, StripOffsets};
use plugin_shared_ui::menu::MenuOpening;
use plugin_shared_ui::snapshot::SnapshotRenderer;
use plugin_shared_ui::theme_preference::EditorTheme;

use super::Message;
use super::menus::MenuTarget;
use super::scope::ScopeMessage;
use super::scope::options::ScopeChange;
use super::tests::Fixture;
use crate::editor_preferences::{ScopeLayout, ScopePlacement, ScopeRendering};
use crate::params::{
    BAND_COUNT_PARAMETER, BYPASS_PARAMETER, CROSSOVER_PARAMETERS, DELTA_PARAMETER, PAN_PARAMETER, Parameters,
    WIDTH_PARAMETER,
};

/// Sample rate of the played signal in hertz.
const SAMPLE_RATE: f64 = 48_000.0;
/// Samples of the played signal for each picture.
const FRAME_SAMPLES: usize = 800;
/// Time of the played signal for each picture.
const FRAME_TIME: Duration = Duration::from_micros(16_667);
/// Pictures' worth of signal that only the history of the scope shows.
const HISTORY_FRAMES: u32 = 500;
/// Pictures that are drawn before the one that is written.
const WARM_UP_FRAMES: usize = 45;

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
            editor.resize(1600.0, 512.0);
        },
    },
    Scene {
        name: "four-bands-small",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 2.0);
            editor.resize(740.0, 512.0);
        },
    },
    Scene {
        name: "three-bands-high",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 1.0);
            editor.resize(900.0, 800.0);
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
        name: "scope-lissajous",
        prepare: |editor| editor.change(ScopeChange::Shown(true)),
    },
    Scene {
        name: "scope-polar-sample-solid",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::PolarSample));
            editor.change(ScopeChange::Rendering(ScopeRendering::Solid));
            editor.change(ScopeChange::Colors(ScopeColors::Phase));
        },
    },
    Scene {
        name: "scope-polar-level",
        prepare: |editor| {
            editor.automate(BAND_COUNT_PARAMETER, 2.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::PolarLevel));
            editor.change(ScopeChange::FrameRate(true));
        },
    },
    Scene {
        name: "scope-position",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::PositionHistogram));
            editor.change(ScopeChange::Colors(ScopeColors::Frequency));
        },
    },
    Scene {
        name: "scope-history",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::MidSideHistory));
        },
    },
    Scene {
        name: "scope-history-solid",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::MidSideHistory));
            editor.change(ScopeChange::Rendering(ScopeRendering::Solid));
            editor.change(ScopeChange::Colors(ScopeColors::Frequency));
        },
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
        name: "scope-in-place",
        prepare: |editor| {
            editor.resize(740.0, 512.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Layout(ScopeLayout::Grid));
            editor.change(ScopeChange::FrameRate(true));
        },
    },
    Scene {
        name: "scope-beside-small",
        prepare: |editor| {
            editor.resize(1026.0, 512.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Display(ScopeDisplay::PositionHistogram));
            editor.change(ScopeChange::FrameRate(true));
        },
    },
    Scene {
        name: "scope-below",
        prepare: |editor| {
            editor.resize(900.0, 900.0);
            editor.change(ScopeChange::Shown(true));
        },
    },
    Scene {
        name: "scope-left-smallest",
        prepare: |editor| {
            editor.resize(878.0, 512.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Placement(ScopePlacement::Left));
        },
    },
    Scene {
        name: "scope-above-smallest",
        prepare: |editor| {
            editor.resize(740.0, 680.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Placement(ScopePlacement::Above));
            editor.change(ScopeChange::Layout(ScopeLayout::Grid));
        },
    },
    Scene {
        name: "scope-beside-large",
        prepare: |editor| {
            editor.resize(1920.0, 1080.0);
            editor.change(ScopeChange::Shown(true));
            editor.change(ScopeChange::Layout(ScopeLayout::Grid));
        },
    },
    Scene {
        name: "scope-mono",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.processor.set_layout(StripLayout::Mono);
            editor.send(Message::Refresh);
        },
    },
    Scene {
        name: "menu-crossover",
        prepare: |editor| {
            let opening = opening(1000.0, 330.0);
            editor.send(Message::OpenMenu(MenuTarget::Slider(CROSSOVER_PARAMETERS[0]), opening));
        },
    },
    Scene {
        name: "menu-scope",
        prepare: |editor| {
            editor.change(ScopeChange::Shown(true));
            editor.send(Message::OpenMenu(MenuTarget::ScopePlot, opening(850.0, 200.0)));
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

/// Signal with a bass in the middle, a tone that leans to the right, and noise with some Side.
#[derive(Default)]
struct Signal {
    /// State of the noise.
    noise: u32,
    /// Samples since the start.
    samples: u32,
}

/// Named state of the editor.
struct Scene {
    /// File name of the picture without the theme.
    name: &'static str,
    /// Leads from the default editor to the state.
    prepare: fn(&mut Fixture),
}

impl Signal {
    /// Plays the time of one frame of a 60 Hz display.
    fn play(&mut self, editor: &mut Fixture) {
        editor.state.parameters.publish(&editor.state.shared);
        editor.processor.begin_block(&StripOffsets::default());
        for _ in 0..FRAME_SAMPLES {
            let seconds = self.samples as f32 / SAMPLE_RATE as f32;
            self.samples += 1;
            let beat = (-6.0 * (seconds * 4.0).fract()).exp();
            let bass = (TAU * 110.0 * seconds).sin() * beat * 0.5;
            let tone = (TAU * 1300.0 * seconds).sin() * 0.12;
            let (center, side) = (self.noise() * 0.1, self.noise() * 0.12);
            let left = tone.mul_add(0.2, bass + center) + side;
            let right = tone + bass + center - side;
            let _ = editor.processor.process_frame([left, right]);
        }
    }

    /// Returns a value of white noise from -0.5 to 0.5.
    fn noise(&mut self) -> f32 {
        self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.noise as f32 / u32::MAX as f32 - 0.5
    }
}

/// Returns an opening of a menu at a place, as a key makes it.
fn opening(x: f32, y: f32) -> MenuOpening {
    MenuOpening {
        anchor: Point::new(x, y),
        press: None,
        bounds: Rectangle::default(),
    }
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
                .expect("sample rate of the signal");
            editor.state.theme.select(theme).expect("theme without storage");
            editor.state.shared.set_metering_enabled(true);
            (scene.prepare)(&mut editor);
            let size = editor.host.window.get();
            let mut draw = |editor: &Fixture| renderer.draw(editor.state.view(), &theme.iced_theme(), size, 1.0, &[]);
            // The scope collects light over several frames, and starts its queue with the first one.
            let mut signal = Signal::default();
            // The history of the scope shows several seconds, which need no pictures.
            if let Some(feed) = editor.state.scope.feed.clone() {
                let start = Instant::now();
                for frame in 0..HISTORY_FRAMES {
                    signal.play(&mut editor);
                    feed.borrow_mut().advance(start + FRAME_TIME * frame);
                }
            }
            for _ in 0..WARM_UP_FRAMES {
                signal.play(&mut editor);
                let _ = draw(&editor);
            }
            let picture = draw(&editor);
            let path = directory.join(format!("{}-{theme:?}.png", scene.name).to_lowercase());
            let [width, height] = picture.size;
            image::save_buffer(path, &picture.pixels, width, height, image::ColorType::Rgba8).expect("picture");
        }
    }
}
