//! Iced shader widget that draws a particle source on every native redraw.

use std::time::Instant;

use iced_baseview::{Event, Length, Rectangle, mouse, wgpu, window};
use iced_widget::{Shader, shader};

use super::history::{ParticlePipeline, StreamState};
use super::source::{EncodedFrame, ParticleSource};

/// Shader program of one source, which redraws continuously while the source is running.
#[derive(Clone)]
pub struct ParticleProgram<Source>(Source);

/// Lightweight description of one frame. The pipeline retains all GPU resources.
pub struct ParticlePrimitive<Source>(Source);

impl<Source: ParticleSource> ParticleProgram<Source> {
    /// Draws the picture of a source.
    pub const fn new(source: Source) -> Self {
        Self(source)
    }
}

impl<Message, Source: ParticleSource> shader::Program<Message> for ParticleProgram<Source> {
    type State = ();
    type Primitive = ParticlePrimitive<Source>;

    /// Runs the source's redraw hook without publishing an application message or relaying the layout.
    fn update(
        &self,
        _state: &mut Self::State,
        event: &Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        if !matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            return None;
        }
        self.0.redraw_requested();
        self.0.is_running().then(shader::Action::request_redraw)
    }

    /// Shares the source with the renderer without copying its particles into the widget tree.
    fn draw(&self, _state: &Self::State, _cursor: mouse::Cursor, _bounds: Rectangle) -> Self::Primitive {
        ParticlePrimitive(self.0.clone())
    }
}

impl<Source: ParticleSource> ParticlePrimitive<Source> {
    /// Encodes a frame for an explicit stream, and reports it to the source when it was drawn.
    pub(super) fn render_stream(
        &self,
        pipeline: &ParticlePipeline<Source>,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        stream: &StreamState<Source>,
    ) {
        let Some(history) = pipeline.histories.get(&self.0.identity().key()) else {
            return;
        };
        let encoding_started = Instant::now();
        if history.render(&pipeline.passes, encoder, target, clip_bounds, stream) {
            self.0.frame_encoded(EncodedFrame {
                encoding_started,
                physical_size: history.targets.size(),
            });
        }
    }
}

impl<Source: ParticleSource> shader::Primitive for ParticlePrimitive<Source> {
    type Pipeline = ParticlePipeline<Source>;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        pipeline.prepare(&self.0, device, queue, *bounds, viewport.scale_factor());
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        self.render_stream(pipeline, encoder, target, clip_bounds, &StreamState::sample(&self.0));
    }
}

impl<Source: ParticleSource> std::fmt::Debug for ParticlePrimitive<Source> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ParticlePrimitive")
            .field(self.0.identity())
            .finish()
    }
}

/// Returns a widget that fills its container with the picture of a source.
/// The surrounding editor owns the axes, the labels, and everything drawn over the plot.
#[must_use]
pub fn particle_view<Message, Source: ParticleSource>(source: Source) -> Shader<Message, ParticleProgram<Source>> {
    Shader::new(ParticleProgram::new(source))
        .width(Length::Fill)
        .height(Length::Fill)
}
