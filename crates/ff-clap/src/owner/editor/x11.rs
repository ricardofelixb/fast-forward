use clack_extensions::gui::{GuiError, GuiSize, PluginGui, Window as ClapWindow};
use clack_host::prelude::PluginMainThreadHandle;
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent,
        xproto::{
            Atom, AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
            PropMode, StackMode, Window as WindowId, WindowClass,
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
        Ok(window)
    }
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

    fn event(&self) -> WindowResult<Option<Event>> {
        Ok(match self.connection.poll_for_event()? {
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

impl Drop for X11 {
    fn drop(&mut self) {
        if let Ok(request) = self.connection.destroy_window(self.id) {
            let _destroyed = request.check();
        }
    }
}
