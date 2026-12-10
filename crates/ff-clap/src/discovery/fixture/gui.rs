// Both fixtures expose the same editor and inject their own call checks.
macro_rules! fixture_gui {
    ($main:ty, $failure:expr, $check:expr) => {
        impl clack_extensions::gui::PluginGuiImpl for $main {
            fn is_api_supported(
                &self,
                config: clack_extensions::gui::GuiConfiguration<'_>,
            ) -> bool {
                config.api_type == clack_extensions::gui::GuiApiType::X11 && !config.is_floating
            }

            fn get_preferred_api(&self) -> Option<clack_extensions::gui::GuiConfiguration<'_>> {
                None
            }

            fn create(
                &self,
                config: clack_extensions::gui::GuiConfiguration<'_>,
            ) -> Result<(), PluginError> {
                if !self.is_api_supported(config) {
                    return Err($failure);
                }
                ($check)(self, $crate::test_editor::Call::Create)
            }

            fn destroy(&self) {
                $crate::test_editor::call($crate::test_editor::Call::Destroy);
            }

            fn get_size(&self) -> Option<clack_extensions::gui::GuiSize> {
                Some(clack_extensions::gui::GuiSize {
                    width: 320,
                    height: 200,
                })
            }

            fn can_resize(&self) -> bool {
                true
            }

            fn adjust_size(
                &self,
                mut size: clack_extensions::gui::GuiSize,
            ) -> Option<clack_extensions::gui::GuiSize> {
                size.width -= size.width % 2;
                Some(size)
            }

            fn set_size(&self, size: clack_extensions::gui::GuiSize) -> Result<(), PluginError> {
                ($check)(
                    self,
                    $crate::test_editor::Call::SetSize(size.width, size.height),
                )
            }

            fn set_scale(&self, _: f64) -> Result<(), PluginError> {
                Err($failure)
            }

            fn set_parent(
                &self,
                _: clack_extensions::gui::Window<'_, '_>,
            ) -> Result<(), PluginError> {
                Err($failure)
            }

            fn set_transient(
                &self,
                _: clack_extensions::gui::Window<'_, '_>,
            ) -> Result<(), PluginError> {
                Err($failure)
            }

            fn show(&self) -> Result<(), PluginError> {
                ($check)(self, $crate::test_editor::Call::Show)
            }

            fn hide(&self) -> Result<(), PluginError> {
                ($check)(self, $crate::test_editor::Call::Hide)
            }
        }
    };
}

pub(super) use fixture_gui;
