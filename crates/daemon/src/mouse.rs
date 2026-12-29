//! Choosing from a list with the mouse. Only the rows of a list get its events.

use std::time::Instant;

use tracing::warn;
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_pointer::{self, ButtonState, WlPointer},
        wl_seat::{self, Capability, WlSeat},
    },
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};

use crate::State;

const LEFT: u32 = 0x110;

pub struct Mouse {
    shapes: Option<WpCursorShapeManagerV1>,
    pointer: Option<(WlPointer, Option<WpCursorShapeDeviceV1>)>,
    at: (f64, f64),
}

impl Mouse {
    pub fn new(shapes: Option<WpCursorShapeManagerV1>) -> Self {
        Self { shapes, pointer: None, at: (0.0, 0.0) }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event else { return };
        let mouse = &mut state.mouse;
        if !capabilities.contains(Capability::Pointer) {
            mouse.pointer = None;
        } else if mouse.pointer.is_none() {
            let pointer = seat.get_pointer(qh, ());
            let shape = mouse.shapes.as_ref().map(|shapes| shapes.get_pointer(&pointer, qh, ()));
            mouse.pointer = Some((pointer, shape));
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wl_pointer::Event;
        let actions = match event {
            // A list that opens under a resting mouse keeps its first choice.
            Event::Enter { serial, surface_x, surface_y, .. } => {
                state.mouse.at = (surface_x, surface_y);
                if let Some((_, Some(shape))) = &state.mouse.pointer {
                    shape.set_shape(serial, Shape::Pointer);
                }
                return;
            }
            Event::Motion { surface_x, surface_y, .. } => {
                if state.mouse.at == (surface_x, surface_y) {
                    return;
                }
                state.mouse.at = (surface_x, surface_y);
                state.popup.choice_at(state.mouse.at).map(|choice| state.controller.on_point(choice))
            }
            Event::Button { button: LEFT, state: WEnum::Value(ButtonState::Pressed), .. } => {
                state.popup.choice_at(state.mouse.at).map(|choice| state.controller.on_pick(choice, Instant::now()))
            }
            _ => return,
        };
        if let Err(error) = state.perform(actions.unwrap_or_default(), qh) {
            warn!("{error:#}");
        }
    }
}

delegate_noop!(State: WpCursorShapeManagerV1);
delegate_noop!(State: WpCursorShapeDeviceV1);
