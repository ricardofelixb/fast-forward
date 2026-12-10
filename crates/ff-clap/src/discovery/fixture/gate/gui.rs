use clack_extensions::gui::{
    GuiApiType, GuiConfiguration, GuiSize, HostGui, PluginGuiImpl, Window,
};
use clack_plugin::prelude::PluginError;

use super::{FAILURE, Main};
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
            Input::Close => Err(FAILURE),
        }
    }

    fn check_gui(&self, step: Call) -> Result<(), PluginError> {
        self.shared.check(false)?;
        call(step).then_some(()).ok_or(FAILURE)
    }
}

impl PluginGuiImpl for Main<'_> {
    fn is_api_supported(&self, config: GuiConfiguration<'_>) -> bool {
        self.shared.gui && config.api_type == GuiApiType::X11 && !config.is_floating
    }

    fn get_preferred_api(&self) -> Option<GuiConfiguration<'_>> {
        None
    }

    fn create(&self, config: GuiConfiguration<'_>) -> Result<(), PluginError> {
        if !self.is_api_supported(config) {
            return Err(FAILURE);
        }
        self.check_gui(Call::Create)
    }

    fn destroy(&self) {
        call(Call::Destroy);
    }

    fn get_size(&self) -> Option<GuiSize> {
        Some(GuiSize {
            width: 320,
            height: 200,
        })
    }

    fn can_resize(&self) -> bool {
        true
    }

    fn adjust_size(&self, mut size: GuiSize) -> Option<GuiSize> {
        size.width -= size.width % 2;
        Some(size)
    }

    fn set_size(&self, size: GuiSize) -> Result<(), PluginError> {
        self.check_gui(Call::SetSize(size.width, size.height))
    }

    fn set_scale(&self, _: f64) -> Result<(), PluginError> {
        Err(FAILURE)
    }

    fn set_parent(&self, _: Window<'_, '_>) -> Result<(), PluginError> {
        Err(FAILURE)
    }

    fn set_transient(&self, _: Window<'_, '_>) -> Result<(), PluginError> {
        Err(FAILURE)
    }

    fn show(&self) -> Result<(), PluginError> {
        self.check_gui(Call::Show)
    }

    fn hide(&self) -> Result<(), PluginError> {
        self.check_gui(Call::Hide)
    }
}
