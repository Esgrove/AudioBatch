//! Converts one Markdown document to a self-contained HTML page.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use math_core::{LatexToMathML, MathCoreConfig, MathDisplay};
use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};

/// Style of every page, for light and dark displays and for printing.
const STYLE: &str = include_str!("style.css");

/// The Markdown extensions that the guides use.
const EXTENSIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_MATH)
    .union(Options::ENABLE_HEADING_ATTRIBUTES);

/// One heading of the contents list.
struct Section {
    /// Level of the heading.
    level: HeadingLevel,
    /// Anchor of the heading.
    anchor: String,
    /// Text of the heading as HTML.
    title: String,
}

/// Collects the parts of a page while its document is converted.
struct Converter<'a> {
    /// Returns the text of a diagram by its path in the source directory.
    diagram: &'a dyn Fn(&str) -> Result<String>,
    /// Converts the formulas.
    formulas: LatexToMathML,
    /// The headings for the contents list.
    sections: Vec<Section>,
    /// Anchors that links point to.
    links: BTreeSet<String>,
}

impl Converter<'_> {
    /// Appends the HTML of one event, together with the following ones up to its end for headings and paragraphs.
    fn convert<'e>(
        &mut self,
        event: Event<'e>,
        events: &mut impl Iterator<Item = Event<'e>>,
        body: &mut String,
    ) -> Result<()> {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                let title = self.inline(events, TagEnd::Heading(level))?;
                let anchor = id.map_or_else(|| anchor(&title), CowStr::into_string);
                let name = level.to_string();
                writeln!(body, "<{name} id=\"{anchor}\">{title}</{name}>")?;
                self.sections.push(Section { level, anchor, title });
            }
            Event::Start(Tag::Paragraph) => {
                let text = self.inline(events, TagEnd::Paragraph)?;
                // A figure is a block of its own, which a paragraph cannot hold.
                if text.starts_with("<figure") && text.trim_end().ends_with("</figure>") {
                    body.push_str(&text);
                } else {
                    writeln!(body, "<p>{text}</p>")?;
                }
            }
            Event::Start(tag @ Tag::Table(_)) => {
                body.push_str("<div class=\"table\">");
                let mut table = vec![Event::Start(tag)];
                for event in events.by_ref() {
                    let ends = event == Event::End(TagEnd::Table);
                    table.push(self.text(event)?);
                    if ends {
                        break;
                    }
                }
                html::push_html(body, table.into_iter());
                body.push_str("</div>\n");
            }
            event => {
                let event = self.text(event)?;
                html::push_html(body, std::iter::once(event));
            }
        }
        Ok(())
    }

    /// Returns the HTML of the inline events up to the end of their block.
    fn inline<'e>(&mut self, events: &mut impl Iterator<Item = Event<'e>>, end: TagEnd) -> Result<String> {
        let mut inline = Vec::new();
        while let Some(event) = events.next() {
            match event {
                Event::End(tag) if tag == end => break,
                Event::Start(Tag::Image { dest_url, .. }) => {
                    let caption = self.inline(events, TagEnd::Image)?;
                    let diagram = self.figure(&dest_url, &caption)?;
                    inline.push(Event::InlineHtml(diagram.into()));
                }
                event => inline.push(self.text(event)?),
            }
        }
        let mut text = String::new();
        html::push_html(&mut text, inline.into_iter());
        Ok(text)
    }

    /// Converts the formulas, collects the link targets, and rejects what a page must not hold.
    fn text<'e>(&mut self, event: Event<'e>) -> Result<Event<'e>> {
        Ok(match event {
            Event::InlineMath(formula) => Event::InlineHtml(self.formula(&formula, MathDisplay::Inline)?.into()),
            Event::DisplayMath(formula) => {
                let formula = self.formula(&formula, MathDisplay::Block)?;
                Event::InlineHtml(format!("<span class=\"formula\">{formula}</span>").into())
            }
            Event::Start(Tag::Link { dest_url, .. }) if !dest_url.starts_with("https://") => {
                let target = dest_url
                    .strip_prefix('#')
                    .with_context(|| format!("The link to {dest_url} leaves the page"))?;
                self.links.insert(target.to_owned());
                Event::Start(Tag::Link {
                    link_type: pulldown_cmark::LinkType::Inline,
                    dest_url,
                    title: CowStr::Borrowed(""),
                    id: CowStr::Borrowed(""),
                })
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                ensure!(
                    text.trim_start().starts_with("<!--"),
                    "The document holds raw HTML: {text}"
                );
                Event::Html(CowStr::Borrowed(""))
            }
            event => event,
        })
    }

    /// Returns the `MathML` of a formula.
    fn formula(&self, formula: &str, display: MathDisplay) -> Result<String> {
        self.formulas
            .convert_with_local_state(formula, display)
            .map(|converted| converted.mathml)
            .map_err(|error| anyhow!("Invalid formula {formula}: {error:?}"))
    }

    /// Returns a figure with an inline diagram and its caption.
    fn figure(&self, path: &str, caption: &str) -> Result<String> {
        let svg = (self.diagram)(path)?;
        ensure!(
            svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"),
            "{path} is not a plain SVG file"
        );
        for forbidden in ["<script", "<style", "<image", "href=", "url(http"] {
            ensure!(!svg.contains(forbidden), "{path} holds {forbidden}");
        }
        Ok(format!(
            "<figure>\n{}\n<figcaption>{caption}</figcaption>\n</figure>\n",
            svg.trim_end()
        ))
    }
}

/// Returns the page of a Markdown document, whose first heading is the title.
///
/// `diagram` returns the text of an SVG file by its path in the source directory.
///
/// # Errors
///
/// Returns an error when the document has no title, a formula or diagram is invalid, a link leads nowhere,
/// an anchor is not unique, or the document holds raw HTML.
pub fn render(markdown: &str, diagram: &dyn Fn(&str) -> Result<String>) -> Result<String> {
    let formulas = LatexToMathML::new(MathCoreConfig::default(), Vec::new())
        .map_err(|(error, _, _)| anyhow!("Invalid formula settings: {error:?}"))?;
    let mut converter = Converter {
        diagram,
        formulas,
        sections: Vec::new(),
        links: BTreeSet::new(),
    };
    let mut events = Parser::new_ext(markdown, EXTENSIONS);
    let mut body = String::with_capacity(markdown.len() * 2);
    while let Some(event) = events.next() {
        converter.convert(event, &mut events, &mut body)?;
    }
    let title = converter
        .sections
        .iter()
        .find(|section| section.level == HeadingLevel::H1)
        .context("The document has no title")?
        .title
        .clone();
    check_links(&body, &converter.links)?;
    let contents = contents(&converter.sections)?;
    Ok(format!(
        "<!DOCTYPE html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"color-scheme\" content=\"light dark\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\n\
         <title>{title}</title>\n\
         <style>\n{STYLE}</style>\n\
         </head>\n\
         <body>\n\
         {contents}\
         <main>\n{body}</main>\n\
         </body>\n\
         </html>\n"
    ))
}

/// Returns the anchor of a heading, with its letters and digits in lower case and hyphens between the words.
fn anchor(title: &str) -> String {
    title
        .to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Returns the list of the chapters and their sections.
fn contents(sections: &[Section]) -> Result<String> {
    let mut list = String::from(
        r#"<nav aria-label="Contents">
<fieldset>
<legend>Theme</legend>
<label><input type="radio" name="theme" value="system" checked>System</label>
<label><input type="radio" name="theme" value="light">Light</label>
<label><input type="radio" name="theme" value="dark">Dark</label>
</fieldset>
<ul>
"#,
    );
    for section in sections {
        let class = match section.level {
            HeadingLevel::H1 => "title",
            HeadingLevel::H2 => "chapter",
            HeadingLevel::H3 => "section",
            _ => continue,
        };
        writeln!(
            list,
            "<li class=\"{class}\"><a href=\"#{}\">{}</a></li>",
            section.anchor, section.title
        )?;
    }
    list.push_str("</ul>\n</nav>\n");
    Ok(list)
}

/// Checks that every anchor is unique and that every link leads to one.
fn check_links(body: &str, links: &BTreeSet<String>) -> Result<()> {
    let mut anchors = BTreeSet::new();
    for attribute in body.split(" id=\"").skip(1) {
        let anchor = attribute.split('"').next().unwrap_or_default();
        if !anchors.insert(anchor) {
            bail!("The anchor {anchor} is not unique");
        }
    }
    let broken = links
        .iter()
        .map(String::as_str)
        .filter(|link| !anchors.contains(link))
        .collect::<Vec<_>>();
    ensure!(broken.is_empty(), "Links to missing sections: {}", broken.join(", "));
    Ok(())
}
