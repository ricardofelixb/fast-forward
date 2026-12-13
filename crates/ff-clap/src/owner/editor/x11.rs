use std::cell::Cell;

use clack_extensions::gui::{GuiError, GuiSize, PluginGui, Window as ClapWindow};
use clack_host::prelude::PluginMainThreadHandle;
use x11rb::{
    connection::Connection,
    properties::{WmSizeHints, WmSizeHintsSpecification},
    protocol::{
        Event as XEvent,
        xkb::{ConnectionExt as _, ID, PerClientFlag},
        xproto::{
            Atom, AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
            GrabMode, Keycode, ModMask, PropMode, StackMode, Window as WindowId, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::{Event, Window, WindowResult};

pub(super) struct X11 {
    connection: RustConnection,
    id: WindowId,
    protocols: Atom,
    delete: Atom,
    space: Cell<Option<Keycode>>,
    space_held: Cell<bool>,
}

impl X11 {
    pub(super) fn open() -> WindowResult<Self> {
        let (connection, screen) = RustConnection::connect(None)?;
        let root = connection.setup().roots[screen].root;
        let id = connection.generate_id()?;
        let protocols = connection
            .intern_atom(false, b"WM_PROTOCOLS")?
            .reply()?
            .atom;
        let delete = connection
            .intern_atom(false, b"WM_DELETE_WINDOW")?
            .reply()?
            .atom;
        let window_type = connection
            .intern_atom(false, b"_NET_WM_WINDOW_TYPE")?
            .reply()?
            .atom;
        let dialog = connection
            .intern_atom(false, b"_NET_WM_WINDOW_TYPE_DIALOG")?
            .reply()?
            .atom;
        connection
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                id,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
            )?
            .check()?;
        let window = Self {
            connection,
            id,
            protocols,
            delete,
            space: Cell::new(None),
            space_held: Cell::new(false),
        };
        window
            .connection
            .change_property8(
                PropMode::REPLACE,
                id,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                b"Fast Forward - Plugin Editor",
            )?
            .check()?;
        window
            .connection
            .change_property32(PropMode::REPLACE, id, protocols, AtomEnum::ATOM, &[delete])?
            .check()?;
        // Tiling window managers can float dialogs without fixed size hints.
        window
            .connection
            .change_property32(
                PropMode::REPLACE,
                id,
                window_type,
                AtomEnum::ATOM,
                &[dialog],
            )?
            .check()?;
        window
            .connection
            .change_property8(
                PropMode::REPLACE,
                id,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"fast-forward-plugin\0Fast Forward\0",
            )?
            .check()?;
        Ok(window)
    }

    fn grab_space(&self) -> WindowResult<()> {
        if self.space.get().is_some() || !detectable_repeat(&self.connection)? {
            return Ok(());
        }
        let Some((key, num_lock)) = space_binding(&self.connection)? else {
            return Ok(());
        };
        let caps = u16::from(ModMask::LOCK);
        // The plugin child can select KeyPress itself, preventing propagation to the parent.
        // Grab on this toplevel, not the root, so separate plugin dialogs keep their keys.
        for bits in [0, caps, num_lock, caps | num_lock]
            .into_iter()
            .take(if num_lock == 0 { 2 } else { 4 })
        {
            if self
                .connection
                .grab_key(
                    false,
                    self.id,
                    bits.into(),
                    key,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?
                .check()
                .is_ok()
            {
                self.space.set(Some(key));
            }
        }
        Ok(())
    }
}

fn detectable_repeat(connection: &RustConnection) -> WindowResult<bool> {
    if !connection.xkb_use_extension(1, 0)?.reply()?.supported {
        return Ok(false);
    }
    // Without this flag, held keys look like a succession of release/press pairs.
    let flag = PerClientFlag::DETECTABLE_AUTO_REPEAT;
    let none = 0_u32.into();
    let reply = connection
        .xkb_per_client_flags(ID::USE_CORE_KBD.into(), flag, flag, none, none, none)?
        .reply()?;
    Ok(u32::from(reply.value) & u32::from(flag) != 0)
}

fn space_binding(connection: &RustConnection) -> WindowResult<Option<(Keycode, u16)>> {
    const SPACE: u32 = 0x0020;
    const NUM_LOCK: u32 = 0xff7f;
    let setup = connection.setup();
    let first = setup.min_keycode;
    let map = connection
        .get_keyboard_mapping(first, setup.max_keycode - first + 1)?
        .reply()?;
    let levels = usize::from(map.keysyms_per_keycode).max(1);
    let keycode = |symbol| {
        (first..=setup.max_keycode)
            .zip(map.keysyms.chunks(levels))
            .find_map(|(key, levels)| (levels.first() == Some(&symbol)).then_some(key))
    };
    let Some(space) = keycode(SPACE) else {
        return Ok(None);
    };
    let mut num_lock = 0;
    if let Some(key) = keycode(NUM_LOCK) {
        let modifiers = connection.get_modifier_mapping()?.reply()?;
        let stride = usize::from(modifiers.keycodes_per_modifier()).max(1);
        for (index, keys) in modifiers.keycodes.chunks(stride).enumerate() {
            if keys.contains(&key) {
                num_lock |= 1 << index;
            }
        }
    }
    Ok(Some((space, num_lock)))
}

impl Window for X11 {
    #[expect(
        unsafe_code,
        reason = "CLAP embedding requires Clack's unsafe parent API"
    )]
    fn parent(&self, gui: PluginGui, plugin: PluginMainThreadHandle<'_>) -> Result<(), GuiError> {
        // SAFETY: open checked creation of this real XID on the owner thread.
        // The editor retains this window and connection, and its live instance,
        // until after PluginGui::destroy on that same thread, even on failure.
        unsafe { gui.set_parent(&plugin, ClapWindow::from_x11_handle(self.id.into())) }
    }

    fn size_hints(&self, size: GuiSize, minimum: GuiSize, resizable: bool) -> WindowResult<()> {
        normal_hints(size, minimum, resizable)
            .set_normal_hints(&self.connection, self.id)?
            .check()?;
        Ok(())
    }

    fn resize(&self, size: GuiSize) -> WindowResult<()> {
        self.connection
            .configure_window(
                self.id,
                &ConfigureWindowAux::new()
                    .width(size.width)
                    .height(size.height),
            )?
            .check()?;
        Ok(())
    }

    fn visible(&self, shown: bool) -> WindowResult<()> {
        if shown {
            self.connection.map_window(self.id)?.check()?;
        } else {
            self.connection.unmap_window(self.id)?.check()?;
        }
        Ok(())
    }

    fn raise(&self) -> WindowResult<()> {
        self.visible(true)?;
        self.connection
            .configure_window(
                self.id,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            )?
            .check()?;
        Ok(())
    }

    fn enable_transport(&self) {
        // A missing extension or conflicting shortcut should not prevent opening the editor.
        let _grabbed = self.grab_space();
    }

    fn event(&self) -> WindowResult<Option<Event>> {
        Ok(match self.connection.poll_for_event()? {
            Some(XEvent::KeyPress(event))
                if event.event == self.id && Some(event.detail) == self.space.get() =>
            {
                (!self.space_held.replace(true)).then_some(Event::ToggleTransport)
            }
            Some(XEvent::KeyRelease(event))
                if event.event == self.id && Some(event.detail) == self.space.get() =>
            {
                self.space_held.set(false);
                None
            }
            Some(XEvent::UnmapNotify(event)) if event.window == self.id => {
                self.space_held.set(false);
                None
            }
            Some(XEvent::ClientMessage(event))
                if event.window == self.id
                    && event.type_ == self.protocols
                    && event.format == 32
                    && event.data.as_data32()[0] == self.delete =>
            {
                Some(Event::Close)
            }
            Some(XEvent::DestroyNotify(event)) if event.window == self.id => Some(Event::Close),
            Some(XEvent::ConfigureNotify(event)) if event.window == self.id => {
                // A queued notification may predate a resize we just requested.
                let size = self.connection.get_geometry(self.id)?.reply()?;
                Some(Event::Resize(GuiSize {
                    width: size.width.into(),
                    height: size.height.into(),
                }))
            }
            _ => None,
        })
    }
}

fn normal_hints(size: GuiSize, minimum: GuiSize, resizable: bool) -> WmSizeHints {
    let dimensions = |size: GuiSize| {
        (
            i32::try_from(size.width).expect("validated X11 width fits i32"),
            i32::try_from(size.height).expect("validated X11 height fits i32"),
        )
    };
    let (width, height) = dimensions(size);
    WmSizeHints {
        size: Some((WmSizeHintsSpecification::ProgramSpecified, width, height)),
        min_size: Some(dimensions(if resizable { minimum } else { size })),
        max_size: (!resizable).then_some((width, height)),
        ..WmSizeHints::default()
    }
}

#[cfg(test)]
#[test]
fn fixed_size_hints_track_a_plugin_requested_resize() {
    let initial = GuiSize {
        width: 320,
        height: 200,
    };
    let resized = GuiSize {
        width: 480,
        height: 300,
    };
    let fixed = normal_hints(resized, initial, false);
    assert!(matches!(
        fixed.size,
        Some((WmSizeHintsSpecification::ProgramSpecified, 480, 300))
    ));
    assert_eq!(fixed.min_size, Some((480, 300)));
    assert_eq!(fixed.max_size, fixed.min_size);
    let resizable = normal_hints(resized, initial, true);
    assert_eq!(resizable.min_size, Some((320, 200)));
    assert_eq!(resizable.max_size, None);
}

impl Drop for X11 {
    fn drop(&mut self) {
        if let Ok(request) = self.connection.destroy_window(self.id) {
            let _destroyed = request.check();
        }
    }
}
