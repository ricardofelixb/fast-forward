use std::path::Path;

use anyhow::Result;
use ff_core::CommandError;
use ff_kontrol::{
    discovery::{self, Access},
    models::VENDOR_ID,
    setup::{self, Installed, Setup, SetupError},
};
use serde::Serialize;

use crate::output;

#[derive(Serialize)]
pub(crate) struct Device {
    pub(crate) model: &'static str,
    pub(crate) product: String,
    pub(crate) usb_id: String,
    pub(crate) access: &'static str,
    pub(crate) verified: bool,
}

pub(crate) fn setup(print: bool, json: bool) -> Result<()> {
    let setup = Setup::system();
    let rule = setup.rule_path();
    if print {
        return output::controller::printed(&rule, setup::RULE, json);
    }
    let installed = setup::install(&setup).map_err(|error| {
        let hint = if matches!(error, SetupError::PkexecMissing) {
            format!(
                "Run fast-forward controller setup --print | sudo tee {}\nThen run sudo udevadm control --reload-rules and sudo udevadm trigger --subsystem-match=hidraw.",
                rule.display(),
            )
        } else {
            "Run fast-forward controller setup to try again.".into()
        };
        CommandError::new(error.code(), error.to_string(), hint)
    })?;
    output::controller::installed(&rule, installed == Installed::Changed, &devices(), json)
}

pub(crate) fn status(json: bool) -> Result<()> {
    output::controller::status(Setup::system().rule_installed(), &devices(), json)
}

fn devices() -> Vec<Device> {
    discovery::find(Path::new("/sys"), Path::new("/dev"))
        .into_iter()
        .map(|found| Device {
            model: found.model.name(),
            product: found.product,
            usb_id: format!("{VENDOR_ID:04x}:{:04x}", found.model.product_id()),
            access: match discovery::access(&found.node) {
                Access::Ok => "ok",
                Access::Denied => "denied",
                Access::Missing => "missing",
            },
            verified: found.model.verified(),
        })
        .collect()
}
