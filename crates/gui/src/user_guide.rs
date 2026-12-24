//! The user guide of the Help menu: the page that the app embeds, and writing it to a file for the browser.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::files::open_path;

/// Page that `cargo xtask guides` builds, which the C++ app embeds too. It needs no other files.
pub const PAGE: &str = include_str!("../../../docs/user-guide/html/AudioBatch-User-Guide.html");
/// Name of the written file, which has the version, so another version does not replace the file.
const FILE_NAME: &str = concat!("AudioBatchRs-User-Guide-", env!("CARGO_PKG_VERSION"), ".html");

/// Writes the guide to the temporary directory and opens it in the default browser.
///
/// # Errors
///
/// Returns a message for the user with the path when the file cannot be written or opened.
pub fn open_user_guide() -> Result<(), String> {
    let directory = std::env::temp_dir();
    write_user_guide(&directory)
        .and_then(|path| open_path(&path))
        .map_err(|error| {
            let path = directory.join(FILE_NAME);
            format!("Could not open the user guide at {}: {error}", path.display())
        })
}

/// Writes the page into a directory, replacing an earlier copy in one step.
fn write_user_guide(directory: &Path) -> io::Result<PathBuf> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(PAGE.as_bytes())?;
    let path = directory.join(FILE_NAME);
    file.persist(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The written file holds the whole page, also when an earlier copy exists.
    #[test]
    fn the_page_replaces_an_earlier_copy() {
        let root = tempfile::tempdir().expect("temporary directory");
        let expected = root.path().join(FILE_NAME);
        std::fs::write(&expected, "earlier").expect("earlier copy");
        let written = write_user_guide(root.path()).expect("written guide");
        assert_eq!(written, expected);
        assert_eq!(std::fs::read_to_string(written).expect("page"), PAGE);
        assert!(write_user_guide(&root.path().join("missing")).is_err());
    }
}
