use clack_extensions::gui::HostGui;
use clack_plugin::prelude::PluginError;

use super::{super::gui::fixture_gui, FAILURE, Main};
use crate::test_editor::{Call, Input, call, take_request};

impl Main<'_> {
    pub(super) fn send_gui_request(&self) -> Result<(), PluginError> {
        if !self.shared.gui {
            return Ok(());
        }
        let Some(request) = take_request() else {
            return Ok(());
        };
        let host = &self.shared.host;
        let gui = host.get_extension::<HostGui>().ok_or(FAILURE)?;
        match request {
            Input::Resize(width, height) => gui
                .request_resize(host, width, height)
                .map_err(|_rejected| FAILURE),
            Input::Show => gui.request_show(host).map_err(|_rejected| FAILURE),
            Input::Hide => gui.request_hide(host).map_err(|_rejected| FAILURE),
            Input::Closed(destroyed) => {
                gui.closed(host, destroyed);
                Ok(())
            }
            Input::Close | Input::ToggleTransport => Err(FAILURE),
        }
    }

    fn check_gui(&self, step: Call) -> Result<(), PluginError> {
        self.shared.check(false)?;
        call(step).then_some(()).ok_or(FAILURE)
    }
}

fixture_gui!(Main<'_>, FAILURE, Main::check_gui);
