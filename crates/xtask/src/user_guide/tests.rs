//! Tests of the user guide pages.

use anyhow::{Result, bail};

use super::page;
use super::{GUIDES, SOURCES, build, with_includes};
use crate::paths::Project;
use crate::session::Session;

/// A diagram that any test document can use.
const DIAGRAM: &str = "<svg viewBox=\"0 0 1 1\" xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0 0\"/></svg>\n";

/// Returns the page of a document with one diagram.
fn render(markdown: &str) -> Result<String> {
    page::render(markdown, &|path| match path {
        "diagram.svg" | "invalid.png" => Ok(DIAGRAM.as_bytes().to_vec()),
        "script.svg" => Ok(b"<svg ><script/></svg>".to_vec()),
        "meter.png" => Ok(b"\x89PNG\r\n\x1a\n\xff".to_vec()),

        _ => bail!("no diagram {path}"),
    })
}

/// Returns the message of the error that a document causes.
fn error(markdown: &str) -> String {
    format!("{:#}", render(markdown).expect_err("the document is invalid"))
}

#[test]
fn a_page_is_self_contained() {
    let page = render("# Guide\n\n## Mid & Side\n\n$M = 1$ and ![A *path*](diagram.svg)\n").expect("the page renders");
    assert!(page.starts_with("<!DOCTYPE html>\n"));
    assert!(page.contains("<title>Guide</title>"));
    assert!(page.contains("<h2 id=\"mid-amp-side\">Mid &amp; Side</h2>") || page.contains("<h2 id=\"mid-side\">"));
    assert!(page.contains("<math>"));
    assert!(page.contains("<svg viewBox"));
    assert!(page.contains("<figcaption>A <em>path</em></figcaption>"));
    for forbidden in ["<script", "<link", "<img", " src="] {
        assert!(!page.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn component_snapshots_are_embedded_without_external_files() {
    let page = render("# Guide\n\n![Live reading](meter.png)\n").expect("the snapshot renders");
    assert!(page.contains("src=\"data:image/png;base64,iVBORw0KGgr/\""));
    assert!(page.contains("<figcaption>Live reading</figcaption>"));
    assert!(page.contains("img-src data:\""));
    assert!(!page.contains("meter.png"));
    assert!(error("# Guide\n\n![Invalid](invalid.png)").contains("not a PNG"));
}

#[test]
fn theme_selection_is_local_to_the_page_and_defaults_to_system() {
    let page = render("# Guide").expect("the page renders");
    let navigation = page.split_once("<nav ").unwrap().1.split_once("<ul>").unwrap().0;
    assert!(navigation.contains("<legend>Theme</legend>"));
    assert_eq!(navigation.matches("type=\"radio\" name=\"theme\"").count(), 3);
    assert_eq!(navigation.matches(" checked").count(), 1);
    assert!(navigation.contains("value=\"system\" checked"));
    for theme in ["light", "dark"] {
        assert!(navigation.contains(&format!("value=\"{theme}\"")));
        assert!(page.contains(&format!("input[value=\"{theme}\"]:checked")));
    }
    assert!(page.contains("#121315") && page.contains("#e4e7ec"));
}

#[test]
fn a_figure_stands_outside_of_a_paragraph() {
    let page = render("# Guide\n\n![Caption](diagram.svg)\n").expect("the page renders");
    assert!(!page.contains("<p><figure>"));
}

#[test]
fn the_contents_list_the_chapters_and_sections() {
    let page = render("# Guide\n\n## One\n\n### Two\n\n#### Three\n").expect("the page renders");
    let contents = page.split("</nav>").next().expect("the page has contents");
    assert!(contents.contains("<li class=\"chapter\"><a href=\"#one\">One</a></li>"));
    assert!(contents.contains("<li class=\"section\"><a href=\"#two\">Two</a></li>"));
    assert!(!contents.contains("Three"));
}

#[test]
fn links_lead_to_sections_or_websites() {
    assert!(render("# Guide\n\n[title](#guide) and [site](https://example.com)\n").is_ok());
    assert!(error("# Guide\n\n[gone](#gone)\n").contains("missing sections: gone"));
    assert!(error("# Guide\n\n| a |\n|---|\n| [gone](#lost) |\n").contains("missing sections: lost"));
    assert!(error("# Guide\n\n[file](other.md)\n").contains("leaves the page"));
}

#[test]
fn invalid_documents_are_refused() {
    assert!(error("Text\n").contains("no title"));
    assert!(error("# Guide\n\n## One\n\n## One\n").contains("not unique"));
    assert!(error("# Guide\n\n$\\nosuchcommand{x}$\n").contains("Invalid formula"));
    assert!(error("# Guide\n\n<b>bold</b>\n").contains("raw HTML"));
    assert!(error("# Guide\n\n![Missing](missing.svg)\n").contains("no diagram"));
    assert!(error("# Guide\n\n![Script](script.svg)\n").contains("<script"));
}

#[test]
fn an_include_line_inserts_a_file() {
    let directory = tempfile::tempdir().expect("a directory");
    std::fs::write(directory.path().join("part.md"), "## Part\r\n").expect("the part is written");
    let markdown = with_includes(directory.path(), "# Guide\n<!-- include: part.md -->\nEnd").expect("the part exists");
    assert_eq!(markdown, "# Guide\n## Part\n\nEnd\n");
    assert!(with_includes(directory.path(), "<!-- include: missing.md -->").is_err());
}

/// The committed pages are what the applications and the installers ship.
#[test]
fn the_committed_pages_match_their_sources() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the crate is two levels below the root");
    let project = Project::native(root.to_path_buf());
    build(&Session::terminal(&project, 1), false).expect("the pages are current");
    for guide in GUIDES {
        assert!(root.join(SOURCES).join(guide.source).is_file());
    }
}

#[test]
fn every_product_copies_its_page_and_a_missing_page_fails() {
    let root = tempfile::tempdir().expect("temporary directory");
    let destination = root.path().join("stage/guides");
    for guide in GUIDES {
        assert!(guide.copy_into(root.path(), &destination).is_err());
        let page = root.path().join(guide.path());
        std::fs::create_dir_all(page.parent().expect("page directory")).expect("page directory");
        std::fs::write(&page, guide.source).expect("page");
        guide.copy_into(root.path(), &destination).expect("copied page");
        let copied = std::fs::read_to_string(destination.join(guide.page)).expect("copied page");
        assert_eq!(copied, guide.source);
    }
}
