use std::{
    fmt,
    sync::{Arc, Mutex, PoisonError, mpsc},
};

/// A keyboard action to perform in the window instead of on the controller thread.
#[derive(Debug, PartialEq, Eq)]
pub enum UiRequest {
    /// Browse instruments.
    Browser {
        /// ID of the armed track, if there is one.
        track: Option<String>,
    },
    /// Open the built-in instrument panel.
    PatchPanel {
        /// ID of the armed track.
        track: String,
    },
    /// Send a key press to the focused view.
    Key(UiKey),
    /// Quantize the selected notes.
    Quantize {
        /// ID of the armed track, if there is one.
        track: Option<String>,
    },
}

/// Keys produced by the 4-D encoder pushes and press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiKey {
    /// Push up.
    Up,
    /// Push down.
    Down,
    /// Push left.
    Left,
    /// Push right.
    Right,
    /// Press the encoder.
    Enter,
}

struct Window {
    send: mpsc::Sender<UiRequest>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// Connects the controller thread to the live window without a UI dependency.
#[derive(Clone, Default)]
pub struct UiLink(Arc<Mutex<Option<Window>>>);

impl fmt::Debug for UiLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiLink").finish_non_exhaustive()
    }
}

impl UiLink {
    /// Replace the window connection. Dropping the receiver restores headless behavior.
    pub fn attach(&self, wake: Box<dyn Fn() + Send + Sync>) -> mpsc::Receiver<UiRequest> {
        let (send, receive) = mpsc::channel();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Window {
            send,
            wake: wake.into(),
        });
        receive
    }

    pub(super) fn send(&self, request: UiRequest) -> bool {
        let wake = {
            let mut window = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(attached) = window.as_ref() else {
                return false;
            };
            if attached.send.send(request).is_err() {
                *window = None;
                return false;
            }
            Arc::clone(&attached.wake)
        };
        wake();
        true
    }
}
