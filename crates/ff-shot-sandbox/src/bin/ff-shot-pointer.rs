//! Keep a virtual mouse attached to the private Wayland seat across scene steps.
#![forbid(unsafe_code)]

use std::{error::Error, io, process::ExitCode};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer, wl_registry},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ignore ZwlrVirtualPointerV1);

fn main() -> ExitCode {
    if drive_pointer().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn drive_pointer() -> Result<(), Box<dyn Error>> {
    let resolution = std::env::args().nth(1).ok_or("missing output resolution")?;
    let (width, height) = resolution.split_once('x').ok_or("expected WIDTHxHEIGHT")?;
    let (width, height) = (width.parse()?, height.parse()?);
    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&queue.handle(), 1..=1, ())?;
    let pointer = manager.create_virtual_pointer(None, &queue.handle(), ());
    let start = std::time::Instant::now();
    for line in io::stdin().lines() {
        let line = line?;
        let time = u32::try_from(start.elapsed().as_millis())?;
        match line.trim() {
            "down" => pointer.button(time, 0x110, wl_pointer::ButtonState::Pressed),
            "up" => pointer.button(time, 0x110, wl_pointer::ButtonState::Released),
            pos => {
                let (x, y) = pos.split_once(' ').ok_or("expected X Y")?;
                pointer.motion_absolute(time, x.parse()?, y.trim().parse()?, width, height);
            }
        }
        pointer.frame();
        connection.roundtrip()?;
    }
    Ok(())
}
