//! Recording X11 substitute for the in-process GUI fixture.
use clack_extensions::gui::{GuiError, GuiSize, PluginGui};
use clack_host::prelude::PluginMainThreadHandle;
use std::sync::{
    Mutex, PoisonError,
    mpsc::{self, Receiver, Sender},
};

use super::{Event, Window, WindowResult};

/// Calls recorded in owner-thread order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    /// Create the parent.
    Window,
    /// Create the plugin GUI.
    Create,
    /// Advertise the preferred size, minimum size, and whether resizing is allowed.
    SizeHints((u32, u32), (u32, u32), bool),
    /// Resize the parent.
    Resize(u32, u32),
    /// Negotiate the plugin's size.
    SetSize(u32, u32),
    /// Embed the GUI (recorded, no real XID).
    Parent,
    /// Map the parent.
    Map,
    /// Show the plugin GUI.
    Show,
    /// Raise the parent.
    Raise,
    /// Hide the plugin GUI.
    Hide,
    /// Unmap the parent.
    Unmap,
    /// Destroy the plugin GUI.
    Destroy,
    /// Release the parent.
    Release,
}

/// An input from the fake WM or plugin GUI.
#[derive(Debug, Clone, Copy)]
pub enum Input {
    /// WM resize or plugin resize request.
    Resize(u32, u32),
    /// Space pressed in the editor.
    ToggleTransport,
    /// WM delete protocol.
    Close,
    /// Plugin visibility request.
    Show,
    /// Plugin visibility request.
    Hide,
    /// Plugin close notification.
    Closed(bool),
}

struct Recording {
    calls: Sender<Call>,
    fail: Option<Call>,
    input: Receiver<Input>,
}

static RECORDER: Mutex<Option<Recording>> = Mutex::new(None);
static REQUEST: Mutex<Option<Input>> = Mutex::new(None);

/// Supplies the next parent and receives its operation trace.
pub fn recording_window(fail: Option<Call>) -> (Sender<Input>, Receiver<Call>) {
    let (window, input) = mpsc::channel();
    let (calls, trace) = mpsc::channel();
    *RECORDER.lock().unwrap_or_else(PoisonError::into_inner) =
        Some(Recording { calls, fail, input });
    (window, trace)
}

/// Queues a plugin request to be sent on its next state save.
pub fn request(input: Input) {
    *REQUEST.lock().unwrap_or_else(PoisonError::into_inner) = Some(input);
}

pub(crate) fn take_request() -> Option<Input> {
    REQUEST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

pub(crate) fn call(event: Call) -> bool {
    RECORDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_none_or(|recorder| {
            let _sent = recorder.calls.send(event);
            recorder.fail != Some(event)
        })
}

pub(super) struct RecordingWindow;

pub(super) fn open() -> Option<RecordingWindow> {
    RECORDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|recorder| {
            let _sent = recorder.calls.send(Call::Window);
            RecordingWindow
        })
}

impl Window for RecordingWindow {
    fn parent(&self, _: PluginGui, _: PluginMainThreadHandle<'_>) -> Result<(), GuiError> {
        call(Call::Parent)
            .then_some(())
            .ok_or(GuiError::SetParentError)
    }

    fn size_hints(&self, size: GuiSize, minimum: GuiSize, resizable: bool) -> WindowResult<()> {
        call(Call::SizeHints(
            (size.width, size.height),
            (minimum.width, minimum.height),
            resizable,
        ));
        Ok(())
    }

    fn resize(&self, size: GuiSize) -> WindowResult<()> {
        call(Call::Resize(size.width, size.height));
        Ok(())
    }

    fn visible(&self, shown: bool) -> WindowResult<()> {
        call(if shown { Call::Map } else { Call::Unmap });
        Ok(())
    }

    fn raise(&self) -> WindowResult<()> {
        call(Call::Raise);
        Ok(())
    }

    fn event(&self) -> WindowResult<Option<Event>> {
        let recorder = RECORDER.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(
            match recorder
                .as_ref()
                .and_then(|recorder| recorder.input.try_recv().ok())
            {
                Some(Input::Close) => Some(Event::Close),
                Some(Input::ToggleTransport) => Some(Event::ToggleTransport),
                Some(Input::Resize(width, height)) => {
                    Some(Event::Resize(GuiSize { width, height }))
                }
                _ => None,
            },
        )
    }
}

impl Drop for RecordingWindow {
    fn drop(&mut self) {
        call(Call::Release);
    }
}
