//! Event-only renderer and retained interface for the interaction tests of the controls and the editors.
//!
//! The module needs no feature.
//! A development dependency
//! that selected one would also turn on the editor parts of the framework in the test builds of a plugin
//! without its editor.

use iced::advanced::widget::{Operation, operation};
use iced::advanced::{renderer, text};
use iced::{Color, Element, Event, Font, Pixels, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;

use crate::theme;
use crate::user_guide::UserGuide;

/// Runs real native widget layout and event dispatch without a GPU, native window, or pixel assertions.
pub struct EventRenderer;

/// Retains the native widget tree across real event batches and modal view rebuilds.
pub struct Driver<Message> {
    /// Interface with its retained widget tree, absent only while a rebuild takes its cache.
    interface: Option<iced::runtime::UserInterface<'static, Message, Theme, EventRenderer>>,
}

impl iced_widget::graphics::geometry::Renderer for EventRenderer {
    type Geometry = <iced::Renderer as iced_widget::graphics::geometry::Renderer>::Geometry;
    type Frame = <iced::Renderer as iced_widget::graphics::geometry::Renderer>::Frame;

    fn new_frame(&self, bounds: Rectangle) -> Self::Frame {
        iced_widget::renderer::wgpu::geometry::Frame::new(bounds)
    }

    fn draw_geometry(&mut self, _: Self::Geometry) {}
}

impl iced::advanced::Renderer for EventRenderer {
    /// Keeps layer setup inert because event tests never rasterize a widget.
    fn start_layer(&mut self, _: Rectangle) {}
    /// Keeps layer teardown inert because event tests never rasterize a widget.
    fn end_layer(&mut self) {}
    /// Retains the event-only renderer contract without applying drawing transforms.
    fn start_transformation(&mut self, _: iced::Transformation) {}
    /// Completes an event-only transform without allocating drawing resources.
    fn end_transformation(&mut self) {}
    /// Discards drawing commands because assertions inspect native events rather than pixels.
    fn fill_quad(&mut self, _: renderer::Quad, _: impl Into<iced::Background>) {}
    /// Requires no frame state between native event batches.
    fn reset(&mut self, _: Rectangle) {}
    /// Rejects image allocation explicitly because no test needs graphics resources.
    fn allocate_image(
        &mut self,
        _: &iced::core::image::Handle,
        callback: impl FnOnce(Result<iced::core::image::Allocation, iced::core::image::Error>) + Send + 'static,
    ) {
        callback(Err(iced::core::image::Error::Unsupported));
    }
}

impl text::Renderer for EventRenderer {
    type Font = Font;
    type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;
    type Editor = <iced::Renderer as text::Renderer>::Editor;

    const ICON_FONT: Font = <iced::Renderer as text::Renderer>::ICON_FONT;
    const CHECKMARK_ICON: char = <iced::Renderer as text::Renderer>::CHECKMARK_ICON;
    const ARROW_DOWN_ICON: char = <iced::Renderer as text::Renderer>::ARROW_DOWN_ICON;
    const SCROLL_UP_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_UP_ICON;
    const SCROLL_DOWN_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_DOWN_ICON;
    const SCROLL_LEFT_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_LEFT_ICON;
    const SCROLL_RIGHT_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_RIGHT_ICON;
    const ICED_LOGO: char = <iced::Renderer as text::Renderer>::ICED_LOGO;

    /// Uses the same numeric face as the editor's native fields.
    fn default_font(&self) -> Font {
        theme::MONO
    }
    /// Uses the editor's production numeric text size for real native layout.
    fn default_size(&self) -> Pixels {
        theme::VALUE_SIZE.into()
    }
    /// Keeps shaping available while discarding rasterization.
    fn fill_paragraph(&mut self, _: &Self::Paragraph, _: Point, _: Color, _: Rectangle) {}
    /// Discards editable-text rasterization while retaining native focus and editing state.
    fn fill_editor(&mut self, _: &Self::Editor, _: Point, _: Color, _: Rectangle) {}
    /// Discards immediate text drawing because no test inspects pixels.
    fn fill_text(&mut self, _: text::Text, _: Point, _: Color, _: Rectangle) {}
}

impl<Message: 'static> Driver<Message> {
    /// Builds a production widget using the same retained runtime dispatch as the embedded editor.
    pub fn new(content: Element<'static, Message, Theme, EventRenderer>) -> Self {
        Self {
            interface: Some(iced::runtime::UserInterface::build(
                content,
                Size::new(400.0, 160.0),
                iced::runtime::user_interface::Cache::new(),
                &mut EventRenderer,
            )),
        }
    }

    /// Reuses the real native cache so modal activation cannot hide a tree replacement bug.
    ///
    /// # Panics
    ///
    /// Panics when an earlier rebuild did not finish.
    pub fn rebuild(&mut self, content: Element<'static, Message, Theme, EventRenderer>) {
        let cache = self
            .interface
            .take()
            .expect("retained interaction interface")
            .into_cache();
        self.interface = Some(iced::runtime::UserInterface::build(
            content,
            Size::new(400.0, 160.0),
            cache,
            &mut EventRenderer,
        ));
    }

    /// Dispatches one real event through the complete retained widget assembly.
    ///
    /// # Panics
    ///
    /// Panics when an earlier rebuild did not finish.
    pub fn send(&mut self, event: Event, cursor: mouse::Cursor) -> Vec<Message> {
        let mut messages = Vec::new();
        self.interface.as_mut().expect("retained interaction interface").update(
            &[event],
            cursor,
            &mut EventRenderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        messages
    }

    /// Sends both native pointer phases rather than manufacturing button or focus messages.
    ///
    /// # Panics
    ///
    /// Panics when an earlier rebuild did not finish.
    pub fn click(&mut self, position: Point) -> Vec<Message> {
        let cursor = mouse::Cursor::Available(position);
        let mut messages = self.send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), cursor);
        messages.extend(self.send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), cursor));
        messages
    }

    /// Runs every native operation phase, including traversal's counting and chained focusing phases.
    ///
    /// # Panics
    ///
    /// Panics when an earlier rebuild did not finish.
    pub fn operate(&mut self, mut operation: Box<dyn Operation>) {
        loop {
            self.interface
                .as_mut()
                .expect("retained interaction interface")
                .operate(&EventRenderer, operation.as_mut());
            match operation.finish() {
                operation::Outcome::Chain(next) => operation = next,
                operation::Outcome::None | operation::Outcome::Some(()) => break,
            }
        }
    }

    /// Queries real native focus by id without depending on private tree shape or a separate focus model.
    ///
    /// # Panics
    ///
    /// Panics when an earlier rebuild did not finish.
    pub fn focused(&mut self, id: &str) -> bool {
        let mut operation = operation::focusable::is_focused(id.to_owned().into());
        self.interface
            .as_mut()
            .expect("retained interaction interface")
            .operate(&EventRenderer, &mut operation::black_box(&mut operation));
        matches!(operation.finish(), operation::Outcome::Some(true))
    }
}

/// Returns the names that a user guide does not mention, in any case.
/// Numbers only tell which one of several controls it is, so "Band 2 Width" looks for "Width".
#[must_use]
pub fn missing_from_guide<'a>(guide: &UserGuide, names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let page = guide.page.replace("&amp;", "&").to_lowercase();
    names
        .into_iter()
        .filter_map(|name| {
            name.rsplit(|character: char| character.is_ascii_digit() || character == ':')
                .map(str::trim)
                .find(|part| !part.is_empty())
        })
        .filter(|name| !page.contains(&name.to_lowercase()))
        .collect()
}
