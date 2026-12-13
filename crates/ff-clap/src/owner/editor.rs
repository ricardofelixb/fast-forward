//! Editor lifecycle on the same owner as the live CLAP instance.
use std::sync::{Mutex, PoisonError, mpsc};

use clack_extensions::gui::{
    GuiApiType, GuiConfiguration, GuiError, GuiSize, HostGuiImpl, PluginGui,
};
use clack_host::prelude::{HostError, PluginMainThreadHandle};

use super::{Active, Message};
use crate::{Instance, StateHandle, host::Shared};

#[cfg(feature = "test-synth")]
pub mod fixture;
mod x11;

/// Why the live editor could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    /// The instance has not started, is offline, or has retired.
    #[error("no live CLAP instance")]
    NoLiveInstance,
    /// The plugin does not implement embedded X11.
    #[error("plugin does not support an embedded X11 editor")]
    Unsupported,
    /// An X11 connection or window operation failed.
    #[error("X display unavailable or unusable: {0}")]
    Display(#[from] Box<dyn std::error::Error + Send + Sync>),
    /// The plugin failed a GUI operation.
    #[error("CLAP editor: {0}")]
    Plugin(#[from] GuiError),
    /// The plugin did not supply a valid initial X11 size.
    #[error("CLAP editor did not provide a valid initial size")]
    Size,
}

impl StateHandle {
    /// Opens or raises this generation's embedded editor on the CLAP owner.
    ///
    /// # Errors
    /// Returns an error if the instance, embedded GUI or X display is unavailable.
    pub fn show_editor(&self) -> Result<(), EditorError> {
        self.open_editor(None)
    }

    /// Opens or raises the editor and sends unmodified Space presses as transport toggles.
    /// A full or disconnected channel drops the notification without blocking the CLAP owner.
    ///
    /// # Errors
    /// Returns an error if the instance, embedded GUI or X display is unavailable.
    pub fn show_editor_with_transport(
        &self,
        toggle: mpsc::SyncSender<()>,
    ) -> Result<(), EditorError> {
        self.open_editor(Some(toggle))
    }

    fn open_editor(&self, toggle: Option<mpsc::SyncSender<()>>) -> Result<(), EditorError> {
        let (reply, result) = mpsc::sync_channel(0);
        self.owner
            .send(Message::Show(self.token, toggle, reply))
            .map_err(|_disconnected| EditorError::NoLiveInstance)?;
        result
            .recv()
            .map_err(|_disconnected| EditorError::NoLiveInstance)?
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Requests {
    resize: Option<GuiSize>,
    visible: Option<bool>,
    closed: Option<bool>,
}

impl Shared {
    fn gui_requests<T>(&self, access: impl FnOnce(&mut Option<Requests>) -> T) -> T {
        access(&mut self.gui.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn request(&self, update: impl FnOnce(&mut Requests)) -> Result<(), HostError> {
        self.gui_requests(|pending| {
            update(
                pending
                    .as_mut()
                    .ok_or(HostError::Message("no open editor"))?,
            );
            Ok(())
        })
    }
}

impl HostGuiImpl for Shared {
    // The owner queries the current resize constraints on every WM resize.
    fn resize_hints_changed(&self) {}

    fn request_resize(&self, size: GuiSize) -> Result<(), HostError> {
        if !valid_size(size) {
            return Err(HostError::Message("size outside X11 window limits"));
        }
        self.request(|pending| pending.resize = Some(size))
    }

    fn request_show(&self) -> Result<(), HostError> {
        self.request(|pending| pending.visible = Some(true))
    }

    fn request_hide(&self) -> Result<(), HostError> {
        self.request(|pending| pending.visible = Some(false))
    }

    fn closed(&self, was_destroyed: bool) {
        let _queued = self.request(|pending| {
            pending.closed = Some(was_destroyed || pending.closed == Some(true));
        });
    }
}

fn valid_size(size: GuiSize) -> bool {
    let valid = 1..=u32::from(u16::MAX);
    valid.contains(&size.width) && valid.contains(&size.height)
}

type WindowResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

trait Window {
    fn parent(&self, gui: PluginGui, plugin: PluginMainThreadHandle<'_>) -> Result<(), GuiError>;
    fn size_hints(&self, size: GuiSize, minimum: GuiSize, resizable: bool) -> WindowResult<()>;
    fn resize(&self, size: GuiSize) -> WindowResult<()>;
    fn visible(&self, shown: bool) -> WindowResult<()>;
    fn raise(&self) -> WindowResult<()>;
    fn enable_transport(&self) {}
    fn event(&self) -> WindowResult<Option<Event>>;
}

enum Event {
    Close,
    Resize(GuiSize),
    ToggleTransport,
}

pub(super) struct Editor {
    window: Box<dyn Window>,
    gui: PluginGui,
    size: GuiSize,
    minimum: GuiSize,
    shown: bool,
    transport: Option<mpsc::SyncSender<()>>,
}

impl Editor {
    fn enable_transport(&mut self, transport: Option<mpsc::SyncSender<()>>) {
        if let Some(transport) = transport {
            self.window.enable_transport();
            self.transport = Some(transport);
        }
    }

    fn visibility(
        &mut self,
        plugin: PluginMainThreadHandle<'_>,
        show: bool,
    ) -> Result<(), EditorError> {
        if show != self.shown {
            if show {
                self.window.visible(true)?;
                // If show partially succeeds, still try to hide before destroy.
                self.shown = true;
                self.gui.show(&plugin)?;
            } else {
                self.gui.hide(&plugin)?;
                self.shown = false;
                self.window.visible(false)?;
            }
        }
        Ok(())
    }

    fn close(self, instance: &mut Instance, destroyed: bool) {
        let pending = instance
            .0
            .access_shared_handler(|host| host.gui_requests(Option::take));
        let plugin = instance.0.plugin_handle();
        if self.shown && !destroyed && pending.and_then(|p| p.closed) != Some(true) {
            let _hidden = self.gui.hide(&plugin);
        }
        // CLAP requires destroy even as acknowledgement of closed(true).
        self.gui.destroy(&plugin);
        // Only now may the backend release its parent window and connection.
    }

    fn advertise_size(&mut self, size: GuiSize, resizable: bool) -> WindowResult<()> {
        // Keep the initial minimum when enlarging, so a resizable GUI can shrink again.
        self.minimum.width = self.minimum.width.min(size.width);
        self.minimum.height = self.minimum.height.min(size.height);
        self.window.size_hints(size, self.minimum, resizable)
    }

    fn resize_from_wm(
        &mut self,
        plugin: PluginMainThreadHandle<'_>,
        mut size: GuiSize,
    ) -> Result<(), EditorError> {
        let actual = size;
        if actual == self.size {
            return Ok(());
        }
        if let Some(hints) = self.gui.get_resize_hints(&plugin) {
            if !hints.can_resize_horizontally {
                size.width = self.size.width;
            }
            if !hints.can_resize_vertically {
                size.height = self.size.height;
            }
        }
        let resizable = self.gui.can_resize(&plugin);
        let achieved = resizable
            .then(|| self.gui.adjust_size(&plugin, size))
            .flatten()
            .filter(|size| valid_size(*size))
            .filter(|size| *size == self.size || self.gui.set_size(&plugin, *size).is_ok())
            .unwrap_or(self.size);
        if achieved != self.size {
            self.advertise_size(achieved, resizable)?;
        }
        if achieved != actual {
            self.window.resize(achieved)?;
        }
        self.size = achieved;
        Ok(())
    }

    fn service(
        &mut self,
        plugin: PluginMainThreadHandle<'_>,
        pending: Requests,
    ) -> Result<bool, EditorError> {
        match self.window.event()? {
            Some(Event::Close) => return Ok(false),
            Some(Event::Resize(size)) if pending.resize.is_none() => {
                self.resize_from_wm(plugin, size)?;
            }
            Some(Event::ToggleTransport) if self.shown => {
                if let Some(transport) = &self.transport {
                    let _queued = transport.try_send(());
                }
            }
            _ => {}
        }
        if let Some(size) = pending.resize {
            if let Err(err) = self
                .advertise_size(size, self.gui.can_resize(&plugin))
                .and_then(|()| self.window.resize(size))
            {
                let _reverted = self.gui.set_size(&plugin, self.size);
                return Err(err.into());
            }
            self.size = size;
        }
        if let Some(show) = pending.visible {
            self.visibility(plugin, show)?;
        }
        Ok(true)
    }
}

impl Active {
    pub(super) fn show_editor(
        &mut self,
        transport: Option<mpsc::SyncSender<()>>,
    ) -> Result<(), EditorError> {
        if self.offline {
            return Err(EditorError::NoLiveInstance);
        }
        self.service_editor();
        if let Some(editor) = &mut self.editor {
            editor.enable_transport(transport);
            let result = editor
                .visibility(self.instance.0.plugin_handle(), true)
                .and_then(|()| Ok(editor.window.raise()?));
            if result.is_err() {
                self.close_editor();
            }
            return result;
        }
        let config = GuiConfiguration {
            api_type: GuiApiType::X11,
            is_floating: false,
        };
        let plugin = self.instance.0.plugin_handle();
        let gui = plugin
            .get_extension::<PluginGui>()
            .filter(|gui| gui.is_api_supported(&plugin, config))
            .ok_or(EditorError::Unsupported)?;
        let window = open_window()?;
        self.instance
            .0
            .access_shared_handler(|host| host.gui_requests(|p| *p = Some(Requests::default())));
        let plugin = self.instance.0.plugin_handle();
        if let Err(err) = gui.create(&plugin, config) {
            self.instance
                .0
                .access_shared_handler(|host| host.gui_requests(Option::take));
            return Err(err.into());
        }
        let mut editor = Editor {
            window,
            gui,
            size: GuiSize {
                width: 1,
                height: 1,
            },
            minimum: GuiSize {
                width: 1,
                height: 1,
            },
            shown: false,
            transport: None,
        };
        editor.enable_transport(transport);
        let result = (|| {
            editor.size = gui
                .get_size(&plugin)
                .filter(|size| valid_size(*size))
                .ok_or(EditorError::Size)?;
            editor.minimum = editor.size;
            editor.advertise_size(editor.size, gui.can_resize(&plugin))?;
            editor.window.resize(editor.size)?;
            editor.window.parent(gui, plugin)?;
            editor.visibility(plugin, true)
        })();
        if result.is_ok() {
            self.editor = Some(editor);
        } else {
            editor.close(&mut self.instance, false);
        }
        result
    }

    pub(super) fn service_editor(&mut self) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let pending = self
            .instance
            .0
            .access_shared_handler(|host| host.gui_requests(|p| p.as_mut().map(std::mem::take)))
            .unwrap_or_default();
        let destroyed = pending.closed;
        if (destroyed.is_some()
            || !matches!(
                editor.service(self.instance.0.plugin_handle(), pending),
                Ok(true)
            ))
            && let Some(editor) = self.editor.take()
        {
            editor.close(&mut self.instance, destroyed == Some(true));
        }
    }

    pub(super) fn close_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            editor.close(&mut self.instance, false);
        }
    }
}

fn open_window() -> Result<Box<dyn Window>, EditorError> {
    #[cfg(feature = "test-synth")]
    if let Some(window) = fixture::open() {
        return Ok(Box::new(window));
    }
    Ok(Box::new(x11::X11::open()?))
}

pub(crate) type GuiRequests = Mutex<Option<Requests>>;
