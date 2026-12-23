//! Reads the settings of this machine, such as signing identities, from the environment or `.env.local`.

use std::path::Path;

/// The untracked file in the repository root with `NAME=value` lines.
const FILE_NAME: &str = ".env.local";

/// Returns a setting from the environment, or from `.env.local` when the environment does not set it.
/// An empty value counts as unset, but still hides the one of the file.
pub fn variable(root: &Path, name: &str) -> Option<String> {
    let value = std::env::var(name).ok().or_else(|| {
        let text = std::fs::read_to_string(root.join(FILE_NAME)).ok()?;
        parse(&text, name)
    });
    value.filter(|value| !value.is_empty())
}

/// Returns the first value of a name, without the quotes around it.
fn parse(text: &str, name: &str) -> Option<String> {
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.trim_end_matches('\r').split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| {
            let value = value.strip_prefix('"').unwrap_or(value);
            value.strip_suffix('"').unwrap_or(value).to_owned()
        })
}

#[cfg(test)]
mod test_parse {
    use super::parse;

    #[test]
    fn values_keep_everything_but_their_quotes() {
        let text = "# TEAM=old\n  TEAM=\"A B (C=D)\"\r\nPLAIN=x\nPLAIN=y\n";
        assert_eq!(parse(text, "TEAM").as_deref(), Some("A B (C=D)"));
        assert_eq!(parse(text, "PLAIN").as_deref(), Some("x"));
        assert_eq!(parse(text, "OTHER"), None);
    }
}
