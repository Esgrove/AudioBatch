# Editing and building the user guides

Edit the Markdown and artwork in this directory, not the generated HTML.
Each product has one guide shared by its C++ and Rust versions.

| Edit | Preview in a browser |
| --- | --- |
| [audiobatch.md](audiobatch.md) | [AudioBatch-User-Guide.html](html/AudioBatch-User-Guide.html) |
| [image-control.md](image-control.md) | [ImageControl-User-Guide.html](html/ImageControl-User-Guide.html) |
| [ms-control.md](ms-control.md) | [MS-Control-User-Guide.html](html/MS-Control-User-Guide.html) |

## Build and check

Run these commands from the repository root:

```shell
# Regenerate the three standalone pages
cargo xtask guides

# Check the renderer and verify that the pages match their sources
cargo test -p audiobatch-xtask user_guide
```

Open the local file in `html/` to preview the complete guide.
A Markdown preview won't expand shared sections or show the final layout.
Check the contents links, tables and figures in a narrow window and in both light and dark themes.

Commit the changed sources, artwork and generated pages together.
The applications and plugins embed the HTML at build time, and the installers copy it.
Rebuild the product to see a change in its embedded guide.
`cargo xtask format` also regenerates the pages after formatting the prose.
`cargo xtask format --check` reports stale pages without rewriting them.

## Structure and shared sections

Use `#` for the page title, `##` for chapters and `###` for sections.
These three levels appear in the table of contents.
Link to a heading with a fragment such as `[Filter phase](#filter-phase)`.
The generator lowercases the heading and joins its words with hyphens.
Keep anchors unique across the assembled page. Use `https://` for external links.

Both plugin guides include [filter phase](crossover-phase.md), [stereo and Mid/Side](stereo.md),
[Width and Recover](width-recovery.md), [crossover design](crossover-design.md) and the [glossary](glossary.md).
Edit a shared file once and review **both** generated pages.
To insert shared text, put the include on its own line with a path relative to this directory:

```markdown
## Crossover design

<!-- include: crossover-design.md -->
```

The generator inserts the file before parsing Markdown. Includes can't contain further includes.
Check which file supplies the heading: `crossover-design.md` starts inside a chapter,
while `glossary.md` already supplies its own chapter title.

## Formulas and figures

Write inline math between single dollar signs and standalone equations between double dollar signs.
For example:

```markdown
At sample rate $f_s$, a window of $N$ samples lasts $T$ seconds.

$$T=\frac{N}{f_s}$$
```

The generator converts the formulas to MathML. No browser script or external math library is needed.
Explain what the calculation describes before introducing the symbols, and give units for the result.

Keep artwork in [diagrams/](diagrams/). Put each image in its own paragraph.
The text in brackets becomes the visible caption, so describe what the reader should notice.

```markdown
![The orange line shows a negative reading while the yellow trend is still positive.](diagrams/correlation-meter.png)
```

- Use SVG for explanatory drawings. Start the file with `<svg ` and give it a `viewBox` and a descriptive `aria-label`.
  The SVG goes directly into the page, so keep IDs unique across figures.
  Use `currentColor` for labels that should follow the theme.
  Avoid scripts, style blocks, linked images and external resources.
- Use PNG for real controls and meters. The generator embeds the bytes as a data URL.
  The screenshot keeps the plugin theme it was captured in, even when the reader changes the page theme.

### Capture a plugin component

The C++ plugin test executables have a snapshot mode that writes editor pictures **instead of running tests**.
For example, with the Windows Release executables already built, run these from the repository root:

```shell
build/plugins-release/image-control/ImageControlTests.exe --snapshots ../guide-snapshots --size medium --scale 200
build/plugins-release/image-control/MSControlTests.exe --snapshots ../guide-snapshots --size medium --scale 200
```

The commands write both themes outside the checkout. Crop just the relevant component and save the crop in `diagrams/`.
Check the caption against the actual values, colours and layout in the crop.
Only the finished crops belong in the guide. Regenerating the HTML doesn't recapture them.

The stock scenes don't reproduce every meter reading in the guides.
For a particular reading or layout, set up the scene in the snapshot code for
[ImageControl](../../cpp/image-control/tests/TestMain.cpp) or
[MS Control](../../cpp/ms-control/tests/TestMain.cpp).
The snapshots omit GPU particles, so use a diagram to illustrate the spectrogram or scope when the particles matter.

## Generator

The [guide builder](../../crates/xtask/src/user_guide/mod.rs) lists the source and output files and expands includes.
The [page renderer](../../crates/xtask/src/user_guide/page.rs) builds the contents, checks internal links,
embeds figures and formulas, and adds the [stylesheet](../../crates/xtask/src/user_guide/style.css).
Each page works offline and offers System, Light and Dark themes.
The [guide tests](../../crates/xtask/src/user_guide/tests.rs)
cover rendering and check the generated pages against disk.
