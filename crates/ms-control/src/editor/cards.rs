//! The cards of the editor with their sliders, switches, and meters.

use std::borrow::Cow;

use iced::widget::{Row, Space, container, text, tooltip};
use iced::{Alignment, Element, Length, Rectangle, Size};
use iced_baseview as iced;
use plugin_shared_dsp::order_crossovers;
use plugin_shared_ui::controls::{
    ChannelAction, Chrome, Dimmed, NumericField, Symbol, at, format_frequency, format_value, hint, numeric_input,
    parameter_slider, segments,
};
use plugin_shared_ui::explanations;
use plugin_shared_ui::meters::{PeakScale, PeakSignal};
use plugin_shared_ui::sound_editor::ControlMessage;
use plugin_shared_ui::theme::{self, ColorRole};

use super::choices::band_count_choice;
use super::effects::ControlEffects;
use super::hints::WIDTH_READOUT_HINT;
use super::layout::{
    BAND_SLIDER_COUNT, BandsLayout, ControlCards, InputLayout, MetersLayout, SLIDER_HEIGHT, band_name,
};
use super::menus::{MenuTarget, with_menu};
use super::view::filling_stack;
use super::{EditorState, Message};
use crate::params::{
    BAND_COUNT_PARAMETER, BAND_PARAMETERS, CROSSOVER_PARAMETERS, INVERT_LEFT_PARAMETER, INVERT_RIGHT_PARAMETER,
    MID_PARAMETER, OUTPUT_GAIN_PARAMETER, PAN_PARAMETER, RECOVER_PARAMETER, SIDE_PARAMETER, SOUND_SCHEMA,
    SWAP_PARAMETER, WIDTH_PARAMETER,
};

/// Size of the value box beside a slider.
const VALUE_SIZE: Size = Size::new(64.0, 22.0);
/// Space at both ends of a slider, which keeps its handle clear of the edge.
const SLIDER_PADDING: f32 = 6.0;
/// Captions of the sliders of a band.
const BAND_CAPTIONS: [&str; BAND_SLIDER_COUNT] = ["Mid", "Side", "Width", "Crossover"];

/// Cards of the main sliders from the left.
const SLIDER_CARDS: [SliderCard; 3] = [
    SliderCard {
        title: "Levels",
        rows: [
            CardSlider {
                id: MID_PARAMETER,
                caption: "Mid",
            },
            CardSlider {
                id: SIDE_PARAMETER,
                caption: "Side",
            },
        ],
    },
    SliderCard {
        title: "Image",
        rows: [
            CardSlider {
                id: WIDTH_PARAMETER,
                caption: "Width",
            },
            CardSlider {
                id: RECOVER_PARAMETER,
                caption: "Recover",
            },
        ],
    },
    SliderCard {
        title: "Output",
        rows: [
            CardSlider {
                id: PAN_PARAMETER,
                caption: "Pan",
            },
            CardSlider {
                id: OUTPUT_GAIN_PARAMETER,
                caption: "Gain",
            },
        ],
    },
];

/// Slider with the caption above it.
struct CardSlider {
    /// Parameter of the slider.
    id: u32,
    /// Caption above the slider.
    caption: &'static str,
}

/// Card with two sliders.
struct SliderCard {
    /// Title of the card.
    title: &'static str,
    /// Upper and lower slider.
    rows: [CardSlider; 2],
}

impl EditorState {
    /// Builds the cards with the controls, or an empty element while the scope takes their place.
    pub fn control_cards(&self, layout: Option<&ControlCards>, effects: ControlEffects) -> Element<'_, Message> {
        let content = filling_stack();
        match layout {
            Some(cards) => content
                .push(self.main_cards(cards, effects))
                .push(self.bands_card(&cards.bands, effects)),
            None => content,
        }
        .into()
    }

    /// Builds the card of the output meters. A mono output has neither a Side nor a stereo image.
    pub fn meters_card(&self, layout: &MetersLayout, effects: ControlEffects) -> Element<'_, Message> {
        let is_stereo = effects.has_stereo_output();
        let peak = |signal: PeakSignal, is_effective: bool, bounds: Rectangle| {
            let meter = Dimmed::new(self.meters.peak_meter(signal), !is_effective);
            let meter = hint(meter, signal.hint(), tooltip::Position::Top);
            at(with_menu(MenuTarget::PeakMeters, meter), bounds)
        };
        let scale: Element<'_, Message> = Element::new(PeakScale::new(self.preferences().meter_range));
        let scale = with_menu(MenuTarget::PeakMeters, scale);
        let correlation = Dimmed::new(self.meters.correlation_meter(), !is_stereo);
        let width = Dimmed::new(self.meters.width_readout(), !is_stereo);
        filling_stack()
            .push(panel(layout.card))
            .push(peak(PeakSignal::Mid, true, layout.mid))
            .push(peak(PeakSignal::Side, is_stereo, layout.side))
            .push(at(scale, layout.scale))
            .push(at(
                hint(correlation, explanations::CORRELATION, tooltip::Position::Top),
                layout.correlation,
            ))
            .push(at(
                Dimmed::new(container(caption_text("Width")).align_right(Length::Fill), !is_stereo),
                layout.width_caption,
            ))
            .push(at(
                hint(width, WIDTH_READOUT_HINT, tooltip::Position::Top),
                layout.width,
            ))
            .into()
    }

    /// Builds the Input, Levels, Image, and Output cards.
    fn main_cards(&self, layout: &ControlCards, effects: ControlEffects) -> Element<'_, Message> {
        let mut content = filling_stack().push(self.input_card(&layout.input, effects));
        for (card, bounds) in SLIDER_CARDS.iter().zip(&layout.sliders) {
            content = content
                .push(panel(bounds.card))
                .push(card_title(card.title, bounds.title));
            for (slider, row) in card.rows.iter().zip(&bounds.rows) {
                let is_effective = effects.is_effective(slider.id);
                content = content
                    .push(caption(slider.caption, is_effective, row.caption))
                    .push(self.slider(slider.id, is_effective, row.slider));
            }
        }
        content.into()
    }

    /// Builds the card of the bands.
    fn bands_card(&self, layout: &BandsLayout, effects: ControlEffects) -> Element<'_, Message> {
        let count = hint(
            segments(band_count_choice(self), layout.count.width),
            self.explanation(BAND_COUNT_PARAMETER),
            tooltip::Position::Bottom,
        );
        let [lowest, ..] = BAND_PARAMETERS;
        let columns = [
            effects.is_effective(lowest.mid),
            effects.is_effective(lowest.side),
            effects.is_effective(lowest.width),
            true,
        ];
        let mut content = filling_stack()
            .push(at(with_menu(MenuTarget::Bands, surface()), layout.card))
            .push(card_title("Bands", layout.title))
            .push(at(with_menu(MenuTarget::Bands, count), layout.count));
        for ((name, is_effective), bounds) in BAND_CAPTIONS
            .into_iter()
            .zip(columns)
            .zip(layout.captions.into_iter().flatten())
        {
            content = content.push(caption(name, is_effective, bounds));
        }
        for (index, (row, band)) in layout.rows.iter().zip(BAND_PARAMETERS).enumerate() {
            let solo = Chrome::new(
                Symbol::Headphones,
                row.solo.size(),
                Some(Message::Control(ControlMessage::Toggle(band.solo))),
                self.is_on(band.solo),
            )
            .id(format!("band-{index}-solo"));
            content = content
                .push(caption(band_name(layout.rows.len(), index), true, row.name))
                .push(at(
                    with_menu(
                        MenuTarget::Button(band.solo),
                        hint(solo, self.explanation(band.solo), tooltip::Position::Bottom),
                    ),
                    row.solo,
                ));
            let switches = [band.swap, band.invert_left, band.invert_right];
            for ((action, id), bounds) in ChannelAction::ALL.into_iter().zip(switches).zip(row.channels) {
                content = content.push(self.channel_button(action, id, bounds, effects));
            }
            content = content
                .push(self.slider(band.mid, effects.is_effective(band.mid), row.mid))
                .push(self.slider(band.side, effects.is_effective(band.side), row.side))
                .push(self.slider(band.width, effects.is_effective(band.width), row.width));

            if let (Some(bounds), Some(&id)) = (row.crossover, CROSSOVER_PARAMETERS.get(index)) {
                content = content.push(self.slider(id, true, bounds));
            }
            let shown = BAND_SLIDER_COUNT - usize::from(row.crossover.is_none());
            for ((name, is_effective), bounds) in BAND_CAPTIONS
                .into_iter()
                .zip(columns)
                .zip(row.captions.into_iter().flatten())
                .take(shown)
            {
                content = content.push(caption(name, is_effective, bounds));
            }
        }
        content.into()
    }

    /// Builds the card with the switches of the input.
    fn input_card(&self, layout: &InputLayout, effects: ControlEffects) -> Element<'_, Message> {
        let switches = [SWAP_PARAMETER, INVERT_LEFT_PARAMETER, INVERT_RIGHT_PARAMETER];
        let mut content = filling_stack()
            .push(panel(layout.card))
            .push(card_title("Input", layout.title));
        for ((action, id), bounds) in ChannelAction::ALL.into_iter().zip(switches).zip(layout.switches) {
            content = content.push(self.channel_button(action, id, bounds, effects));
        }
        content.into()
    }

    /// The global switches stay editable when dimmed. Band switches require two input channels.
    fn channel_button(
        &self,
        action: ChannelAction,
        id: u32,
        bounds: Rectangle,
        effects: ControlEffects,
    ) -> Element<'_, Message> {
        let spec = SOUND_SCHEMA.parameter(id).expect("channel switch");
        let effective = effects.is_effective(id);
        let enabled = effective || super::band_channel_action(id).is_none();
        let button = action
            .button(spec, bounds.size(), self.is_on(id), enabled, &self.explanation(id))
            .map(Message::Control);
        if enabled {
            at(
                with_menu(
                    MenuTarget::Button(id),
                    Dimmed::new(button, !effective).surface(ColorRole::Panel),
                ),
                bounds,
            )
        } else {
            at(button, bounds)
        }
    }

    /// Builds the slider of a parameter with its value box and its explanation.
    fn slider(&self, id: u32, is_effective: bool, bounds: Rectangle) -> Element<'_, Message> {
        let spec = SOUND_SCHEMA.parameter(id).expect("parameter of a slider");
        let value = self.sound.normalized(id);
        let slider = container(Element::from(parameter_slider(spec, value, SLIDER_HEIGHT)).map(Message::Control))
            .padding([0.0, SLIDER_PADDING])
            .width(Length::Fill);
        let draft = self.sound.draft_of(id);
        let shown = self.value_text(id, value);
        let entry = numeric_input(NumericField {
            id,
            text: draft.map_or_else(|| shown.as_ref(), |draft| draft.text.as_str()),
            size: VALUE_SIZE,
            invalid: draft.is_some_and(|draft| draft.invalid),
            active: draft.is_some(),
            blocked: self.sound.modal_shown(),
        });
        let row = Row::new()
            .push(hint(slider, self.explanation(id), tooltip::Position::Top))
            .push(entry.map(Message::Control))
            .height(bounds.height)
            .align_y(Alignment::Center);
        at(
            with_menu(MenuTarget::Slider(id), Dimmed::new(row, !is_effective)),
            bounds,
        )
    }

    /// Returns the text of a parameter value.
    /// A crossover shows the frequency that the processor applies, which its neighbours can move.
    fn value_text(&self, id: u32, normalized: f64) -> Cow<'static, str> {
        let applied = CROSSOVER_PARAMETERS
            .iter()
            .position(|&crossover| crossover == id)
            .and_then(|index| order_crossovers(self.strip().crossovers)?.get(index).copied());
        if let Some(frequency) = applied {
            return format_frequency(f64::from(frequency)).into();
        }
        SOUND_SCHEMA
            .parameter(id)
            .map_or_else(Cow::default, |spec| format_value(spec, normalized).into())
    }
}

/// Draws the surface of a card.
pub fn panel(bounds: Rectangle) -> Element<'static, Message> {
    at(surface(), bounds)
}

/// Fills an element with the surface of a card.
fn surface() -> Element<'static, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::panel)
        .into()
}

/// Shows the title of a card.
fn card_title(title: &'static str, bounds: Rectangle) -> Element<'static, Message> {
    let title = text(title)
        .font(theme::SEMIBOLD)
        .size(theme::SECTION_TITLE_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .style(theme::colored(ColorRole::Text));
    at(container(title).center_y(Length::Fill), bounds)
}

/// Shows a caption, which fades with a control that has no effect.
fn caption(content: &'static str, is_effective: bool, bounds: Rectangle) -> Element<'static, Message> {
    let caption = container(caption_text(content)).center_y(Length::Fill);
    at(Dimmed::new(caption, !is_effective), bounds)
}

/// Styles the text of a caption.
fn caption_text(content: &'static str) -> iced::widget::Text<'static> {
    text(content)
        .size(theme::LABEL_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .style(theme::colored(ColorRole::TextSecondary))
}
