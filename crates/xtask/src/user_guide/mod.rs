//! Builds the user guides, one self-contained HTML page per product, from the Markdown in `docs/user-guide/`.
//!
//! A page holds its style, inline SVG diagrams, PNG snapshots and formulas as `MathML`,
//! so it needs no script, no network, and no other file.
//! The applications, the plugins, and the installers embed or copy the committed pages.

mod page;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};

use crate::session::Session;

/// Directory of the Markdown sources, relative to the repository root.
const SOURCES: &str = "docs/user-guide";

/// Starts the line that inserts another Markdown file, as a comment that other Markdown viewers hide.
const INCLUDE_PREFIX: &str = "<!-- include: ";

/// Ends the line that inserts another Markdown file.
const INCLUDE_SUFFIX: &str = " -->";

/// Guide of both applications.
pub const AUDIOBATCH: Guide = Guide {
    source: "audiobatch.md",
    page: "AudioBatch-User-Guide.html",
};
/// Guide of `ImageControl`.
pub const IMAGE_CONTROL: Guide = Guide {
    source: "image-control.md",
    page: "ImageControl-User-Guide.html",
};
/// Guide of MS Control.
pub const MS_CONTROL: Guide = Guide {
    source: "ms-control.md",
    page: "MS-Control-User-Guide.html",
};

/// Every guide.
const GUIDES: [Guide; 3] = [AUDIOBATCH, IMAGE_CONTROL, MS_CONTROL];

/// One guide with its source and its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide {
    /// Name of the Markdown file in the source directory.
    source: &'static str,
    /// Name of the generated page in the `html` directory of the sources.
    page: &'static str,
}

impl Guide {
    /// Copies the committed page into a directory of an installer or a bundle, creating the directory.
    ///
    /// # Errors
    ///
    /// Returns an error when the page is missing or cannot be copied.
    pub fn copy_into(self, root: &Path, directory: &Path) -> Result<()> {
        let page = root.join(self.path());
        std::fs::create_dir_all(directory)?;
        std::fs::copy(&page, directory.join(self.page))
            .with_context(|| format!("Failed to copy the user guide {}", page.display()))?;
        Ok(())
    }

    /// Returns the path of the page, relative to the repository root.
    fn path(self) -> String {
        format!("{SOURCES}/html/{}", self.page)
    }
}

/// Writes the pages of all guides, or only checks that they match their sources.
///
/// # Errors
///
/// Returns an error when a source is missing or invalid, such as one with a broken link or formula,
/// or without `write`, when a page is outdated.
pub fn build(session: &Session<'_>, write: bool) -> Result<()> {
    let root = &session.project.root;
    let mut outdated = Vec::new();
    for guide in GUIDES {
        let path = guide.path();
        let page = render(&root.join(SOURCES), guide.source).with_context(|| format!("Failed to build {path}"))?;
        // Git may check the page out with other line endings, which are not a difference.
        let current = std::fs::read_to_string(root.join(&path)).unwrap_or_default();
        if current.replace("\r\n", "\n") == page {
            continue;
        }
        if write && session.executes() {
            let destination = root.join(&path);
            std::fs::create_dir_all(destination.parent().context("a page is in a directory")?)?;
            std::fs::write(&destination, &page)?;
            session.note(&format!("Built {path}"))?;
        } else {
            outdated.push(path);
        }
    }
    ensure!(
        outdated.is_empty() || !session.executes(),
        "Outdated user guides, build them with cargo xtask guides: {}",
        outdated.join(", ")
    );
    Ok(())
}

/// Returns the page of a Markdown file in the source directory.
fn render(sources: &Path, name: &str) -> Result<String> {
    let markdown = with_includes(sources, &read(sources, name)?)?;
    page::render(&markdown, &|image| {
        let path = sources.join(image);
        std::fs::read(&path).with_context(|| format!("Failed to read {}", path.display()))
    })
}

/// Reads a source file with plain line feeds.
fn read(sources: &Path, name: &str) -> Result<String> {
    let path = sources.join(name);
    let text = std::fs::read_to_string(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    Ok(text.replace("\r\n", "\n"))
}

/// Replaces the include lines with the files they name, which cannot include others.
fn with_includes(sources: &Path, markdown: &str) -> Result<String> {
    let mut result = String::with_capacity(markdown.len());
    for line in markdown.lines() {
        match line
            .strip_prefix(INCLUDE_PREFIX)
            .and_then(|rest| rest.strip_suffix(INCLUDE_SUFFIX))
        {
            Some(name) => {
                let included = read(sources, name)?;
                if included.lines().any(|line| line.starts_with(INCLUDE_PREFIX)) {
                    bail!("{name} is included and includes another file itself");
                }
                result.push_str(&included);
            }
            None => result.push_str(line),
        }
        result.push('\n');
    }
    Ok(result)
}
