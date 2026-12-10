use std::{
    io::{self, Write},
    path::Path,
};

use anyhow::Result;
use ff_engine::{ControllerState, ControllerStatus};
use serde_json::json;

use super::write_json;
use crate::controller::Device;

pub(crate) fn printed(rule: &Path, text: &str, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        write_json(out, &json!({"rule": rule, "text": text}))
    } else {
        out.write_all(text.as_bytes())?;
        Ok(())
    }
}

pub(crate) fn installed(rule: &Path, changed: bool, devices: &[Device], json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(
            out,
            &json!({"rule": rule, "changed": changed, "devices": devices}),
        );
    }
    if changed {
        writeln!(out, "Installed {}.", rule.display())?;
    } else {
        writeln!(out, "{} is already installed.", rule.display())?;
    }
    write_devices(out, devices)
}

pub(crate) fn status(rule_installed: bool, devices: &[Device], json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(
            out,
            &json!({"rule_installed": rule_installed, "devices": devices}),
        );
    }
    let rule = if rule_installed {
        "installed"
    } else {
        "not installed"
    };
    writeln!(out, "Controller udev rule: {rule}.")?;
    write_devices(out, devices)
}

pub(crate) fn startup_hint(status: &ControllerStatus) -> Result<()> {
    if let Some(hint) = &status.hint {
        writeln!(io::stderr().lock(), "{hint}")?;
    }
    Ok(())
}

pub(super) fn write_live(mut out: impl Write, status: &ControllerStatus) -> Result<()> {
    let state = match status.state {
        ControllerState::Disabled => "disabled",
        ControllerState::Absent => "absent",
        ControllerState::NoAccess => "no access",
        ControllerState::Busy => "busy",
        ControllerState::Connected => "connected",
    };
    write!(out, "Controller: {state}")?;
    if let Some(model) = &status.model {
        let verification = if status.verified == Some(false) {
            ", unverified"
        } else {
            ""
        };
        write!(out, " ({model}{verification})")?;
    }
    writeln!(out, ".")?;
    if let Some(hint) = &status.hint {
        writeln!(out, "{hint}")?;
    }
    Ok(())
}

fn write_devices(mut out: impl Write, devices: &[Device]) -> Result<()> {
    if devices.is_empty() {
        writeln!(out, "No supported Komplete Kontrol keyboards found.")?;
    }
    for device in devices {
        let verification = if device.verified { "" } else { ", unverified" };
        writeln!(
            out,
            "{} [{}]: {}{verification}",
            device.product, device.usb_id, device.access
        )?;
    }
    if devices.iter().any(|device| device.access == "denied") {
        writeln!(out, "Run fast-forward controller setup once.")?;
    }
    Ok(())
}
