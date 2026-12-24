//! Interaction tests of the parameter slider through the native event dispatch.

use iced::advanced::widget::operation;
use iced::widget::{Column, Space, Stack, container, mouse_area, pin, slider, text_input};
use iced::{Point, touch};

use super::*;
use crate::controls::{Chrome, Direction, Symbol, parameter_slider};
use crate::sound_editor::ControlMessage;
use crate::test_schema::{GAIN, MID, SCHEMA, SIDE};
use crate::test_support::{Driver, EventRenderer};

/// Messages of an editor whose controls sit behind and in front of a modal dialog.
#[derive(Clone, Debug)]
enum Message {
    Control(ControlMessage),
    BandControls,
    CloseSettings,
    Contrast(f32),
    Correlation,
    DividerNudge(f32),
    Drag,
    Ignore,
    Settings,
}

/// Builds the production slider of the output gain.
fn gain_slider(value: f64) -> FocusSafeSlider<'static, f64, ControlMessage> {
    parameter_slider(SCHEMA.parameter(GAIN).expect("gain"), value, 26.0)
}

/// Returns the name that focuses the production slider of the output gain.
fn gain_slider_name() -> String {
    format!("parameter-slider-{GAIN}")
}

/// Builds the same stack layering as the production callout with native controls in front and behind its barrier.
fn modal_view(blocked: bool) -> Element<'static, Message, Theme, EventRenderer> {
    let background = Column::new()
        .push(iced::core::Element::<'_, _, Theme, EventRenderer>::from(gain_slider(0.5)).map(Message::Control))
        .push(
            text_input("", "12")
                .id("background-input")
                .on_input(|_| Message::Ignore),
        )
        .width(200.0);
    let mut stack = Stack::new()
        .push(modal_background(background, blocked))
        .width(400.0)
        .height(160.0);
    if blocked {
        stack = stack
            .push(
                mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill))
                    .on_press(Message::CloseSettings),
            )
            .push(
                pin(mouse_area(
                    Column::new()
                        .push(FocusSafeSlider::new(
                            slider(0.0..=1.0, 0.5, Message::Contrast).step(0.01_f32).height(26.0),
                        ))
                        .push(text_input("", "34").id("settings-input").on_input(|_| Message::Ignore))
                        .width(150.0),
                )
                .on_press(Message::Ignore))
                .x(220.0)
                .y(40.0),
            )
            .push(
                pin(Chrome::new(
                    Symbol::Settings,
                    Size::new(24.0, 24.0),
                    Some(Message::Settings),
                    true,
                ))
                .x(370.0),
            );
    }
    stack.into()
}

/// Creates a real key press with its logical and physical identity for native widget dispatch.
fn key(key: keyboard::Key, code: keyboard::key::Code, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: text.map(Into::into),
        repeat: false,
    })
}

/// Creates an arrow edit with the same native event shape as embedded keyboard input.
fn arrow_up() -> Event {
    key(
        keyboard::Key::Named(keyboard::key::Named::ArrowUp),
        keyboard::key::Code::ArrowUp,
        None,
    )
}

/// Reuses the production parameter widget while testing its adapter's explicit completion and focus builders.
fn configured_slider(value: f64) -> FocusSafeSlider<'static, f64, ControlMessage> {
    gain_slider(value)
        .id("test-parameter-slider")
        .on_release(ControlMessage::EndGesture)
        .height(26.0)
}

#[test]
fn ordinary_and_shift_wheel_use_native_steps_without_retaining_synthetic_reset_modifiers() {
    let mut driver = Driver::new(configured_slider(0.5).into());
    let cursor = mouse::Cursor::Available(Point::new(100.0, 13.0));
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    assert!(matches!(
        driver.send(wheel.clone(), cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.501).abs() < f64::EPSILON
    ));
    let _ = driver.send(
        Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::SHIFT)),
        cursor,
    );
    assert!(matches!(
        driver.send(wheel, cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.5011).abs() < f64::EPSILON
    ));
    // A normal click after wheel adaptation must position the rail, not take native command-click reset.
    assert!(matches!(
        driver.click(Point::new(300.0, 13.0)).as_slice(),
        [ControlMessage::Change(GAIN, value), ControlMessage::EndGesture] if (*value - 0.75).abs() < f64::EPSILON
    ));
}

#[test]
fn double_click_resets_native_default_and_closes_once_without_resuming_a_drag() {
    let mut driver = Driver::new(configured_slider(0.5).into());
    let position = Point::new(300.0, 13.0);
    assert!(matches!(
        driver.click(position).as_slice(),
        [ControlMessage::Change(GAIN, _), ControlMessage::EndGesture]
    ));
    let expected = SCHEMA.parameter(GAIN).expect("gain").default_normalized;
    let messages = driver.click(position);
    assert!(matches!(
        messages.as_slice(),
        [ControlMessage::Change(GAIN, value), ControlMessage::EndGesture] if (*value - expected).abs() < f64::EPSILON
    ));
    assert!(
        driver
            .send(
                Event::Mouse(mouse::Event::CursorMoved {
                    position: Point::new(200.0, 13.0)
                }),
                mouse::Cursor::Available(Point::new(200.0, 13.0)),
            )
            .is_empty()
    );
    assert!(
        driver
            .send(
                Event::Window(iced::window::Event::Unfocused),
                mouse::Cursor::Unavailable,
            )
            .is_empty()
    );
}

#[test]
fn command_reset_interruption_closes_once_and_slider_focus_routes_arrows_and_numeric_requests() {
    let mut driver = Driver::new(configured_slider(0.5).into());
    let cursor = mouse::Cursor::Available(Point::new(100.0, 13.0));
    let _ = driver.send(
        Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::COMMAND)),
        cursor,
    );
    assert!(matches!(
        driver
            .send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), cursor)
            .as_slice(),
        [ControlMessage::Change(GAIN, _)]
    ));
    assert!(matches!(
        driver
            .send(
                Event::Window(iced::window::Event::Unfocused),
                mouse::Cursor::Unavailable
            )
            .as_slice(),
        [ControlMessage::EndGesture]
    ));
    assert!(
        driver
            .send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), cursor,)
            .is_empty()
    );
    let _ = driver.send(Event::Window(iced::window::Event::Focused), mouse::Cursor::Unavailable);
    driver.operate(Box::new(operation::focusable::focus("test-parameter-slider".into())));
    assert!(driver.focused("test-parameter-slider"));
    assert!(matches!(
        driver.send(arrow_up(), mouse::Cursor::Unavailable).as_slice(),
        [ControlMessage::Change(GAIN, _)]
    ));
    for event in [
        key(
            keyboard::Key::Named(keyboard::key::Named::Enter),
            keyboard::key::Code::Enter,
            None,
        ),
        key(
            keyboard::Key::Named(keyboard::key::Named::Space),
            keyboard::key::Code::Space,
            None,
        ),
    ] {
        assert!(matches!(
            driver.send(event, mouse::Cursor::Unavailable).as_slice(),
            [ControlMessage::NumericFocus(GAIN)]
        ));
    }
}

#[test]
fn chrome_native_traversal_stable_ids_skip_disabled_and_pointer_resize_and_activate_from_keyboard() {
    let view = iced::widget::Column::new()
        .push(Chrome::new(
            Symbol::Settings,
            Size::new(24.0, 24.0),
            Some(Message::Settings),
            false,
        ))
        .push(Chrome::new(Symbol::Undo, Size::new(24.0, 24.0), None, false))
        .push(Chrome::handle(
            Symbol::Resize,
            Size::new(24.0, 24.0),
            |_| Message::Drag,
            Message::Ignore,
        ))
        .push(
            Chrome::new(
                Symbol::Disclosure(Direction::Up),
                Size::new(72.0, 20.0),
                Some(Message::Correlation),
                false,
            )
            .id("correlation-disclosure"),
        )
        .push(
            Chrome::new(
                Symbol::Disclosure(Direction::Down),
                Size::new(72.0, 20.0),
                Some(Message::BandControls),
                false,
            )
            .id("band-controls-disclosure"),
        );
    let mut driver: Driver<Message> = Driver::new(view.into());
    driver.operate(Box::new(operation::focusable::focus_next::<()>()));
    assert!(driver.focused("settings"));
    let enter = key(
        keyboard::Key::Named(keyboard::key::Named::Enter),
        keyboard::key::Code::Enter,
        None,
    );
    assert!(matches!(
        driver.send(enter, mouse::Cursor::Unavailable).as_slice(),
        [Message::Settings]
    ));
    let tab = key(
        keyboard::Key::Named(keyboard::key::Named::Tab),
        keyboard::key::Code::Tab,
        None,
    );
    assert!(driver.send(tab, mouse::Cursor::Unavailable).is_empty());
    driver.operate(Box::new(operation::focusable::focus_next::<()>()));
    assert!(driver.focused("correlation-disclosure"));
    let space = key(
        keyboard::Key::Named(keyboard::key::Named::Space),
        keyboard::key::Code::Space,
        None,
    );
    assert!(matches!(
        driver.send(space, mouse::Cursor::Unavailable).as_slice(),
        [Message::Correlation]
    ));
    driver.operate(Box::new(operation::focusable::focus_next::<()>()));
    assert!(driver.focused("band-controls-disclosure"));
    driver.operate(Box::new(operation::focusable::focus_previous::<()>()));
    assert!(driver.focused("correlation-disclosure"));
    assert!(!driver.focused("band-controls-disclosure"));
    assert!(!driver.focused("undo"));
    assert!(!driver.focused("resize-grip"));
}

#[test]
fn focused_divider_uses_screen_space_steps_and_preserves_host_modifier_shortcuts() {
    let mut driver = Driver::new(
        Chrome::handle(
            Symbol::Divider,
            Size::new(200.0, 10.0),
            |_| Message::Drag,
            Message::Ignore,
        )
        .on_nudge(Message::DividerNudge)
        .into(),
    );
    assert!(driver.send(arrow_up(), mouse::Cursor::Unavailable).is_empty());
    driver.operate(Box::new(operation::focusable::focus("split-divider".into())));
    for (named, code, expected) in [
        (keyboard::key::Named::ArrowUp, keyboard::key::Code::ArrowUp, -8.0),
        (keyboard::key::Named::ArrowDown, keyboard::key::Code::ArrowDown, 8.0),
    ] {
        let event = key(keyboard::Key::Named(named), code, None);
        assert!(matches!(
            driver.send(event.clone(), mouse::Cursor::Unavailable).as_slice(),
            [Message::DividerNudge(delta)] if (*delta - expected).abs() < f32::EPSILON
        ));
        let mut fine = event.clone();
        if let Event::Keyboard(keyboard::Event::KeyPressed { modifiers, .. }) = &mut fine {
            *modifiers = keyboard::Modifiers::SHIFT;
        }
        assert!(matches!(
            driver.send(fine, mouse::Cursor::Unavailable).as_slice(),
            [Message::DividerNudge(delta)] if (*delta - expected.signum()).abs() < f32::EPSILON
        ));
        for modifier in [
            keyboard::Modifiers::CTRL,
            keyboard::Modifiers::ALT,
            keyboard::Modifiers::LOGO,
        ] {
            let mut shortcut = event.clone();
            if let Event::Keyboard(keyboard::Event::KeyPressed { modifiers, .. }) = &mut shortcut {
                *modifiers = modifier;
            }
            assert!(driver.send(shortcut, mouse::Cursor::Unavailable).is_empty());
        }
    }
    let _ = driver.send(
        Event::Window(iced::window::Event::Unfocused),
        mouse::Cursor::Unavailable,
    );
    assert!(driver.send(arrow_up(), mouse::Cursor::Unavailable).is_empty());
}

#[test]
fn production_slider_deactivation_releases_mouse_and_touch_drags_before_any_following_motion() {
    for compact in [false, true] {
        for touch_drag in [false, true] {
            let mut slider = gain_slider(0.5);
            if compact {
                slider = slider.style(theme::compact_slider).height(14.0);
            }
            let mut driver = Driver::new(slider.into());
            let position = Point::new(300.0, 7.0);
            let press = if touch_drag {
                Event::Touch(touch::Event::FingerPressed {
                    id: touch::Finger(1),
                    position,
                })
            } else {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            };
            let messages = driver.send(press, mouse::Cursor::Available(position));
            assert!(matches!(messages.as_slice(), [ControlMessage::Change(GAIN, _)]));
            let messages = driver.send(
                Event::Window(iced::window::Event::Unfocused),
                mouse::Cursor::Unavailable,
            );
            assert!(matches!(messages.as_slice(), [ControlMessage::EndGesture]));
            assert!(
                driver
                    .send(
                        Event::Window(iced::window::Event::Unfocused),
                        mouse::Cursor::Unavailable
                    )
                    .is_empty()
            );
            // The production slider survives an ordinary view rebuild with its released native state.
            driver.rebuild(gain_slider(0.75).into());
            assert!(
                driver
                    .send(Event::Window(iced::window::Event::Focused), mouse::Cursor::Unavailable)
                    .is_empty()
            );
            let position = Point::new(100.0, 7.0);
            for motion in [
                Event::Mouse(mouse::Event::CursorMoved { position }),
                Event::Touch(touch::Event::FingerMoved {
                    id: touch::Finger(1),
                    position,
                }),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ] {
                assert!(driver.send(motion, mouse::Cursor::Available(position)).is_empty());
            }
            assert!(matches!(
                driver.click(position).as_slice(),
                [ControlMessage::Change(GAIN, _), ControlMessage::EndGesture]
            ));
        }
    }
}

#[test]
fn production_slider_preserves_native_keyboard_wheel_and_modifier_reset_after_deactivation() {
    let mut driver = Driver::new(gain_slider(0.5).height(26.0).into());
    driver.operate(Box::new(operation::focusable::focus(gain_slider_name().into())));
    let cursor = mouse::Cursor::Available(Point::new(100.0, 13.0));
    assert!(matches!(
        driver.send(arrow_up(), cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.501).abs() < f64::EPSILON
    ));
    let modifiers = keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT;
    let _ = driver.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), cursor);
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    assert!(matches!(
        driver.send(wheel.clone(), cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.5011).abs() < f64::EPSILON
    ));
    assert!(
        driver
            .send(
                Event::Window(iced::window::Event::Unfocused),
                mouse::Cursor::Unavailable
            )
            .is_empty()
    );
    assert!(matches!(
        driver.send(wheel, cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.502).abs() < f64::EPSILON
    ));
    assert!(matches!(
        driver.send(arrow_up(), cursor).as_slice(),
        [ControlMessage::Change(GAIN, value)] if (*value - 0.503).abs() < f64::EPSILON
    ));
}

#[test]
fn assembled_modal_blocks_background_keyboard_wheel_touch_and_pointer_but_keeps_callout_and_opener() {
    let mut driver = Driver::new(modal_view(false));
    driver.operate(Box::new(operation::focusable::focus(gain_slider_name().into())));
    let cursor = mouse::Cursor::Available(Point::new(100.0, 13.0));
    assert!(matches!(
        driver.send(arrow_up(), cursor).as_slice(),
        [Message::Control(ControlMessage::Change(GAIN, _))]
    ));
    let modifiers = Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL));
    let _ = driver.send(modifiers.clone(), cursor);
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    assert!(matches!(
        driver.send(wheel.clone(), cursor).as_slice(),
        [Message::Control(ControlMessage::Change(GAIN, _))]
    ));
    driver.rebuild(modal_view(true));
    assert!(
        driver
            .send(
                Event::Window(iced::window::Event::RedrawRequested(std::time::Instant::now())),
                cursor,
            )
            .is_empty()
    );
    // Retained native modifiers prove that wheel suppression comes from the barrier, not a fresh slider state.
    for event in [
        arrow_up(),
        modifiers,
        wheel,
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(50.0, 13.0),
        }),
    ] {
        assert!(driver.send(event, cursor).is_empty());
    }
    for event in [
        Event::Touch(touch::Event::FingerPressed {
            id: touch::Finger(1),
            position: Point::new(100.0, 13.0),
        }),
        Event::Touch(touch::Event::FingerMoved {
            id: touch::Finger(1),
            position: Point::new(150.0, 13.0),
        }),
        Event::Touch(touch::Event::FingerLifted {
            id: touch::Finger(1),
            position: Point::new(150.0, 13.0),
        }),
    ] {
        assert!(
            !driver
                .send(event, cursor)
                .iter()
                .any(|message| matches!(message, Message::Control(ControlMessage::Change(..))))
        );
    }
    assert!(matches!(
        driver.click(Point::new(100.0, 13.0)).as_slice(),
        [Message::CloseSettings]
    ));
    assert!(matches!(
        driver.click(Point::new(380.0, 12.0)).as_slice(),
        [Message::Settings]
    ));
    assert!(matches!(
        driver
            .send(arrow_up(), mouse::Cursor::Available(Point::new(260.0, 53.0)))
            .as_slice(),
        [Message::Contrast(value)] if (*value - 0.5).abs() > 0.0
    ));
    let _ = driver.send(
        Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::NONE)),
        mouse::Cursor::Unavailable,
    );
    assert!(matches!(
        driver.click(Point::new(300.0, 53.0)).as_slice(),
        [Message::Contrast(_)]
    ));
    driver.rebuild(modal_view(false));
    assert!(matches!(
        driver.send(arrow_up(), cursor).as_slice(),
        [Message::Control(ControlMessage::Change(GAIN, _))]
    ));
}

#[test]
fn assembled_modal_excludes_background_native_focus_operations_but_retains_foreground_traversal() {
    let mut driver = Driver::new(modal_view(false));
    driver.operate(Box::new(operation::focusable::focus("background-input".into())));
    assert!(driver.focused("background-input"));
    driver.rebuild(modal_view(true));
    assert!(!driver.focused("background-input"));
    driver.operate(Box::new(operation::focusable::focus("background-input".into())));
    driver.operate(Box::new(operation::focusable::focus_next::<()>()));
    assert!(driver.focused("settings-input"));
    assert!(!driver.focused("background-input"));
    let input = key(
        keyboard::Key::Character("5".into()),
        keyboard::key::Code::Digit5,
        Some("5"),
    );
    assert!(matches!(
        driver.send(input, mouse::Cursor::Unavailable).as_slice(),
        [Message::Ignore]
    ));
}

/// A modifier that is released while a dialog covers a slider does not stay with the slider,
/// so the next click moves it instead of resetting it.
#[test]
fn a_modifier_released_behind_a_modal_reaches_the_background() {
    let mut driver = Driver::new(modal_view(false));
    let position = Point::new(300.0, 13.0);
    let cursor = mouse::Cursor::Available(position);
    for (blocked, modifiers) in [(false, keyboard::Modifiers::COMMAND), (true, keyboard::Modifiers::NONE)] {
        driver.rebuild(modal_view(blocked));
        let event = Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers));
        assert!(driver.send(event, cursor).is_empty());
    }
    driver.rebuild(modal_view(false));
    let messages = driver.click(position);
    assert!(
        matches!(
            messages.as_slice(),
            [Message::Control(ControlMessage::Change(GAIN, value)), Message::Control(ControlMessage::EndGesture)]
                if (*value - 0.75).abs() < f64::EPSILON
        ),
        "{messages:?}"
    );
}

/// A wheel event without a vertical part leaves a slider alone, also while Control enables the native wheel steps.
#[test]
fn horizontal_and_empty_wheel_events_change_nothing() {
    let mut driver = Driver::new(configured_slider(0.5).into());
    let cursor = mouse::Cursor::Available(Point::new(100.0, 13.0));
    for modifiers in [keyboard::Modifiers::NONE, keyboard::Modifiers::CTRL] {
        let _ = driver.send(Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), cursor);
        for delta in [
            mouse::ScrollDelta::Lines { x: 1.0, y: 0.0 },
            mouse::ScrollDelta::Lines { x: 0.0, y: 0.0 },
            mouse::ScrollDelta::Pixels { x: -12.0, y: 0.0 },
            mouse::ScrollDelta::Pixels { x: 0.0, y: -0.0 },
        ] {
            let messages = driver.send(Event::Mouse(mouse::Event::WheelScrolled { delta }), cursor);
            assert!(messages.is_empty(), "{delta:?} gives {messages:?}");
        }
    }
}

/// Arrow keys edit the slider with the focus wherever the pointer is, and no slider while none has it.
#[test]
fn arrow_keys_edit_only_the_focused_slider() {
    let sliders = [MID, SIDE].map(|id| parameter_slider(SCHEMA.parameter(id).expect("trim"), 0.5, 26.0).into());
    let mut driver = Driver::new(Column::with_children(sliders).into());
    let over = |row: f32| mouse::Cursor::Available(Point::new(100.0, 26.0f32.mul_add(row, 13.0)));
    for cursor in [over(0.0), over(1.0)] {
        assert!(driver.send(arrow_up(), cursor).is_empty());
    }
    for (focused, name) in [
        (MID, format!("parameter-slider-{MID}")),
        (SIDE, format!("parameter-slider-{SIDE}")),
    ] {
        driver.operate(Box::new(operation::focusable::focus(name.into())));
        for cursor in [over(0.0), over(1.0), mouse::Cursor::Unavailable] {
            let messages = driver.send(arrow_up(), cursor);
            assert!(
                matches!(messages.as_slice(), [ControlMessage::Change(id, _)] if *id == focused),
                "{messages:?} with the focus on {focused} and the pointer at {cursor:?}"
            );
        }
    }
}
