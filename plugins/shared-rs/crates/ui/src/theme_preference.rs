//! The dark or light theme that every editor of the plugins shares, and the small file that stores it.
//!
//! The C++ and Rust plugins read the same file, so one choice themes them all.
//! It is one `theme=` line of text below the user's application data folder.

use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use iced_baseview::Theme;

/// How often an open editor reads the file again, which bounds how long it takes to follow another process.
pub const THEME_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Largest preference file that is read. A larger one selects the dark theme.
pub const MAX_THEME_PREFERENCE_BYTES: usize = 4096;

/// Folder and name of the preference file below the user's application data folder.
const PREFERENCE_FILE_PATH: [&str; 2] = ["esgrove", "PluginPreferences.txt"];
/// Key of the line that holds the theme name.
const THEME_KEY: &[u8] = b"theme";

/// The theme of every editor in this process, and the file that shares it with other processes.
///
/// When the file cannot be written, the chosen theme stays for the process and the file is no longer read,
/// so a later poll never undoes the choice.
pub struct ThemePreference {
    /// Preference file, absent when the theme lives only in memory.
    file: Option<PathBuf>,
    /// Whether the light theme is selected, which every editor reads without a lock.
    light: AtomicBool,
    /// Serializes file access, and holds whether the file still decides the theme.
    follows_file: Mutex<bool>,
}

/// The selectable themes of the editors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EditorTheme {
    /// Light text on dark surfaces.
    #[default]
    Dark,
    /// Dark text on light surfaces.
    Light,
}

impl ThemePreference {
    /// Opens a preference file and reads its theme.
    #[must_use]
    pub fn open(file: PathBuf) -> Self {
        let preference = Self {
            file: Some(file),
            ..Self::in_memory()
        };
        preference.refresh();
        preference
    }

    /// Creates a dark preference without a file, for tests and for users without an application data folder.
    #[must_use]
    pub const fn in_memory() -> Self {
        Self {
            file: None,
            light: AtomicBool::new(false),
            follows_file: Mutex::new(true),
        }
    }

    /// Returns the preference of this process, which reads and writes the user's file.
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: LazyLock<Arc<ThemePreference>> =
            LazyLock::new(|| Arc::new(default_file().map_or_else(ThemePreference::in_memory, ThemePreference::open)));
        Arc::clone(&SHARED)
    }

    /// Returns the selected theme.
    #[must_use]
    pub fn current(&self) -> EditorTheme {
        if self.light.load(Ordering::Relaxed) {
            EditorTheme::Light
        } else {
            EditorTheme::Dark
        }
    }

    /// Selects a theme for every editor and replaces the file as a whole,
    /// so another reader sees the earlier or the new theme.
    ///
    /// # Errors
    ///
    /// Returns the failure to write the file. The theme still applies to this process.
    pub fn select(&self, theme: EditorTheme) -> io::Result<()> {
        let mut follows_file = self.follows_file.lock().unwrap_or_else(PoisonError::into_inner);
        let written = self.file.as_deref().map_or(Ok(()), |file| write_theme(file, theme));
        *follows_file = written.is_ok();
        self.apply(theme);
        drop(follows_file);
        written
    }

    /// Reads the file again, which is how a choice of another process arrives.
    pub fn refresh(&self) {
        let follows_file = self.follows_file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(file) = self.file.as_deref().filter(|_| *follows_file) {
            self.apply(read_theme(file).unwrap_or_default());
        }
    }

    /// Publishes a theme to the editors of this process.
    fn apply(&self, theme: EditorTheme) {
        self.light.store(theme == EditorTheme::Light, Ordering::Relaxed);
    }
}

impl EditorTheme {
    /// Every theme, in the order it is offered.
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];

    /// Returns the name that the preference file stores.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Returns the option text of the theme.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    /// Returns the Iced theme that [`palette`](crate::theme::palette) resolves the colors from.
    #[must_use]
    pub const fn iced_theme(self) -> Theme {
        match self {
            Self::Dark => Theme::Dark,
            Self::Light => Theme::Light,
        }
    }
}

/// Returns the text of a preference file that holds a theme.
#[must_use]
pub fn theme_preference_text(theme: EditorTheme) -> String {
    format!("theme={}\n", theme.name())
}

/// Returns the theme that the bytes of a preference file select: the value of the first line with the `theme` key.
///
/// Blanks around the key and the value are ignored, and other lines are skipped.
/// Bytes without such a line, or with an unknown name, select the dark theme.
#[must_use]
pub fn theme_from_preference(bytes: &[u8]) -> EditorTheme {
    bytes
        .split(|&byte| byte == b'\n')
        .find_map(|line| {
            let separator = line.iter().position(|&byte| byte == b'=')?;
            let (key, value) = line.split_at(separator);
            (trimmed(key) == THEME_KEY).then(|| trimmed(value.get(1..).unwrap_or_default()))
        })
        .filter(|&name| name == EditorTheme::Light.name().as_bytes())
        .map_or(EditorTheme::Dark, |_| EditorTheme::Light)
}

/// Returns the preference file next to the preset libraries of the plugins.
/// A sandboxed host gives the plugin the file of its own container.
fn default_file() -> Option<PathBuf> {
    dirs::data_dir().map(|directory| {
        PREFERENCE_FILE_PATH
            .iter()
            .fold(directory, |path, component| path.join(component))
    })
}

/// Reads the theme of a preference file, or nothing for a file that is missing, too large, or unreadable.
fn read_theme(file: &Path) -> Option<EditorTheme> {
    // A named pipe or a device could block the read, so only a regular file is opened.
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::with_capacity(MAX_THEME_PREFERENCE_BYTES + 1);
    std::fs::File::open(file)
        .ok()?
        .take(MAX_THEME_PREFERENCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_THEME_PREFERENCE_BYTES).then(|| theme_from_preference(&bytes))
}

/// Returns bytes without the blanks at their ends.
const fn trimmed(mut bytes: &[u8]) -> &[u8] {
    while let [b' ' | b'\t' | b'\r', rest @ ..] | [rest @ .., b' ' | b'\t' | b'\r'] = bytes {
        bytes = rest;
    }
    bytes
}

/// Replaces a preference file through a temporary one beside it, creating its folder when needed.
fn write_theme(file: &Path, theme: EditorTheme) -> io::Result<()> {
    let directory = file
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "The preference file has no folder"))?;
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(theme_preference_text(theme).as_bytes())?;
    temporary.persist(file).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a scratch folder and a preference file in a subfolder that does not exist yet, as on a first run.
    fn scratch() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("scratch folder");
        let file = directory.path().join("esgrove").join("PluginPreferences.txt");
        (directory, file)
    }

    /// Replaces the file as another process would.
    fn replace(file: &Path, content: &[u8]) {
        std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        std::fs::write(file, content).expect("preference");
    }

    #[test]
    fn the_first_theme_line_decides() {
        for theme in EditorTheme::ALL {
            assert_eq!(theme_from_preference(theme_preference_text(theme).as_bytes()), theme);
        }
        for text in [
            "theme=light",
            " theme = light \r\n",
            "# note\nother=1\n\ttheme\t=\tlight\n",
            "theme=light\ntheme=dark\n",
        ] {
            assert_eq!(theme_from_preference(text.as_bytes()), EditorTheme::Light, "{text:?}");
        }
        for text in [
            "",
            "\n\n",
            "theme=",
            "theme=Light",
            "xtheme=light",
            "theme light",
            "theme=dark\ntheme=light\n",
            "=light",
            "Theme=light\n",
            "theme=solarized\n",
        ] {
            assert_eq!(theme_from_preference(text.as_bytes()), EditorTheme::Dark, "{text:?}");
        }
        assert_eq!(
            theme_from_preference(b"\xff\xfe\ntheme=light\n\x80"),
            EditorTheme::Light
        );
    }

    #[test]
    fn a_selected_theme_reaches_another_preference_of_the_same_file() {
        let (_directory, file) = scratch();
        let first = ThemePreference::open(file.clone());
        assert_eq!(first.current(), EditorTheme::Dark);
        assert!(!file.exists());
        let second = ThemePreference::open(file.clone());
        first.select(EditorTheme::Light).expect("written preference");
        assert_eq!(first.current(), EditorTheme::Light);
        assert_eq!(std::fs::read(&file).expect("preference"), b"theme=light\n");
        second.refresh();
        assert_eq!(second.current(), EditorTheme::Light);
        replace(&file, b"theme=dark\n");
        first.refresh();
        assert_eq!(first.current(), EditorTheme::Dark);
    }

    #[test]
    fn unusable_files_select_the_dark_theme() {
        let (_directory, file) = scratch();
        replace(&file, b"theme=light\n");
        let preference = ThemePreference::open(file.clone());
        let mut oversized = b"theme=light\n".to_vec();
        oversized.resize(MAX_THEME_PREFERENCE_BYTES, b'x');
        replace(&file, &oversized);
        preference.refresh();
        assert_eq!(preference.current(), EditorTheme::Light);
        oversized.push(b'x');
        for content in [&oversized[..], b"", b"light"] {
            replace(&file, content);
            preference.refresh();
            assert_eq!(preference.current(), EditorTheme::Dark);
        }
        std::fs::remove_file(&file).expect("removed preference");
        std::fs::create_dir(&file).expect("folder in place of the file");
        preference.refresh();
        assert_eq!(preference.current(), EditorTheme::Dark);
    }

    #[test]
    fn a_failed_write_keeps_the_chosen_theme() {
        let (directory, _) = scratch();
        let blocker = directory.path().join("blocker");
        std::fs::write(&blocker, b"not a folder").expect("blocker");
        let preference = ThemePreference::open(blocker.join("PluginPreferences.txt"));
        assert!(preference.select(EditorTheme::Light).is_err());
        assert_eq!(preference.current(), EditorTheme::Light);
        preference.refresh();
        assert_eq!(preference.current(), EditorTheme::Light);
    }

    #[test]
    fn a_preference_in_memory_needs_no_file() {
        let preference = ThemePreference::in_memory();
        preference.select(EditorTheme::Light).expect("no file to write");
        preference.refresh();
        assert_eq!(preference.current(), EditorTheme::Light);
    }
}
