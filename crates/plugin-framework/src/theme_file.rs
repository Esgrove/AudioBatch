//! Text format of the small file that shares the theme of the editors between the C++ and Rust plugins.
//!
//! It is one `theme=` line. The editors own the file and the themes, so nothing here depends on them.

/// Key of the line that holds the theme name.
const THEME_KEY: &[u8] = b"theme";

/// Returns the text of a file that holds a theme name.
#[must_use]
pub fn theme_file_text(name: &str) -> String {
    format!("theme={name}\n")
}

/// Returns the theme name that the bytes of a file hold: the value of the first line with the `theme` key.
///
/// Blanks around the key and the value are ignored, and other lines are skipped.
#[must_use]
pub fn theme_file_name(bytes: &[u8]) -> Option<&[u8]> {
    bytes.split(|&byte| byte == b'\n').find_map(|line| {
        let separator = line.iter().position(|&byte| byte == b'=')?;
        let (key, value) = line.split_at(separator);
        (trimmed(key) == THEME_KEY).then(|| trimmed(value.get(1..).unwrap_or_default()))
    })
}

/// Returns bytes without the blanks at their ends.
const fn trimmed(mut bytes: &[u8]) -> &[u8] {
    while let [b' ' | b'\t' | b'\r', rest @ ..] | [rest @ .., b' ' | b'\t' | b'\r'] = bytes {
        bytes = rest;
    }
    bytes
}
