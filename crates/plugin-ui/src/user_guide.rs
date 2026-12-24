//! The user guide of a plugin: the page that the plugin embeds, the way to open it, and its row in Settings.
//!
//! The page needs no other files, so it is written to the temporary directory and opened in the default browser.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use iced::widget::{Column, text, tooltip};
use iced::{Element, Length};
use iced_baseview as iced;

use crate::controls::{SETTINGS_CONTENT_WIDTH, control, hint};
use crate::theme::{self, ColorRole};

/// Label of the button and of the context menu row.
pub const USER_GUIDE_LABEL: &str = "User guide";

/// The embedded guide of one plugin.
#[derive(Clone, Copy, Debug)]
pub struct UserGuide {
    /// Name of the plugin, which starts the name of the written file.
    pub name: &'static str,
    /// Version of the plugin, so another version does not replace the file.
    pub version: &'static str,
    /// Text of the page.
    pub page: &'static str,
}

impl UserGuide {
    /// Writes the guide to the temporary directory and opens it in the default browser.
    ///
    /// # Errors
    ///
    /// Returns a message for the user with the path when the file cannot be written or opened.
    pub fn open(&self) -> Result<(), String> {
        self.open_with(&std::env::temp_dir(), open_file)
    }

    /// Writes the guide to a directory and hands it to an opener.
    fn open_with(&self, directory: &Path, opener: impl FnOnce(&Path) -> io::Result<()>) -> Result<(), String> {
        let path = directory.join(self.file_name());
        self.write(directory)
            .map_err(|error| format!("Could not write the user guide to {}: {error}", path.display()))?;
        opener(&path).map_err(|error| format!("Could not open the user guide at {}: {error}", path.display()))
    }

    /// Writes the page into a directory, replacing an earlier copy in one step.
    fn write(&self, directory: &Path) -> io::Result<PathBuf> {
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(self.page.as_bytes())?;
        let path = directory.join(self.file_name());
        file.persist(&path)?;
        Ok(path)
    }

    /// Returns the name of the written file, such as "MS-Control-RS-User-Guide-1.0.0.html".
    fn file_name(&self) -> String {
        format!("{}-User-Guide-{}.html", self.name.replace(' ', "-"), self.version)
    }
}

/// Returns the button that opens the guide, with the message of the last failure below it.
#[must_use]
pub fn user_guide_row<Message: Clone + 'static>(open: Message, error: Option<&str>) -> Element<'static, Message> {
    let button = control(
        USER_GUIDE_LABEL,
        SETTINGS_CONTENT_WIDTH,
        Some(open),
        false,
        ColorRole::Accent,
    );
    let row = Column::new().push(hint(
        button,
        "Open the user guide in the browser, with instructions, recommendations, and the calculations.",
        tooltip::Position::Top,
    ));
    row.push(error.map(|error| {
        text(error.to_owned())
            .size(theme::LABEL_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
            .style(theme::colored(ColorRole::Muted))
    }))
    .into()
}

/// Opens a file with its default application.
/// The macOS tool reports a missing application, while Explorer's exit code says nothing.
fn open_file(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        let status = Command::new("/usr/bin/open").arg(path).status()?;
        return status
            .success()
            .then_some(())
            .ok_or_else(|| io::Error::other("no application opened it"));
    }
    Command::new("explorer.exe").arg(path).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guide with a short page.
    const GUIDE: UserGuide = UserGuide {
        name: "MS Control RS",
        version: "1.0.0",
        page: "<!DOCTYPE html>",
    };

    /// The opener gets a file with the whole page, also when an earlier copy exists.
    #[test]
    fn the_page_is_written_before_it_is_opened() {
        let root = tempfile::tempdir().expect("temporary directory");
        let path = root.path().join("MS-Control-RS-User-Guide-1.0.0.html");
        std::fs::write(&path, "an earlier and longer copy of the page").expect("earlier copy");
        let mut opened = None;
        GUIDE
            .open_with(root.path(), |file| {
                opened = Some((file.to_owned(), std::fs::read_to_string(file)?));
                Ok(())
            })
            .expect("opened guide");
        assert_eq!(opened, Some((path, GUIDE.page.to_owned())));
    }

    /// A failure names the file, so the user can find it.
    #[test]
    fn failures_name_the_file() {
        let root = tempfile::tempdir().expect("temporary directory");
        let missing = root.path().join("missing");
        let write_error = GUIDE
            .open_with(&missing, |_| panic!("nothing to open"))
            .expect_err("no directory");
        let open_error = GUIDE
            .open_with(root.path(), |_| Err(io::Error::other("no browser")))
            .expect_err("no browser");
        for error in [&write_error, &open_error] {
            assert!(error.contains("MS-Control-RS-User-Guide-1.0.0.html"), "{error}");
        }
        assert!(open_error.ends_with("no browser"), "{open_error}");
    }
}
