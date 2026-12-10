//! Find Komplete Kontrol devices without sending them HID reports.

use std::{
    fs::{self, DirEntry, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};

use crate::models::{Model, VENDOR_ID};

/// A supported device reported by the hidraw class in sysfs.
#[derive(Debug, Eq, PartialEq)]
pub struct Found {
    /// The recognized keyboard model.
    pub model: Model,
    /// The corresponding device node under the supplied device root.
    pub node: PathBuf,
    /// The product name without the vendor prefix, as seen in MIDI port names.
    pub product: String,
}

/// Find supported keyboards in the supplied sysfs and device roots, in node name order.
pub fn find(sys_root: &Path, dev_root: &Path) -> Vec<Found> {
    let Ok(entries) = fs::read_dir(sys_root.join("class/hidraw")) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|entry| read_device(&entry, dev_root))
        .collect();
    found.sort_unstable_by(|a, b| a.node.cmp(&b.node));
    found
}

fn read_device(entry: &DirEntry, dev_root: &Path) -> Option<Found> {
    let text = fs::read_to_string(entry.path().join("device/uevent")).ok()?;
    let field = |key| text.lines().find_map(|line| line.strip_prefix(key));
    let mut id = field("HID_ID=")?.split(':');
    let _bus = u16::from_str_radix(id.next()?, 16).ok()?;
    let vendor = u16::from_str_radix(id.next()?, 16).ok()?;
    let product_id = u16::from_str_radix(id.next()?, 16).ok()?;
    if vendor != VENDOR_ID || id.next().is_some() {
        return None;
    }
    let model = Model::from_product_id(product_id)?;
    let name = field("HID_NAME=")?;
    let product = name.strip_prefix("Native Instruments ").unwrap_or(name);
    if product.is_empty() {
        return None;
    }
    Some(Found {
        model,
        node: dev_root.join(entry.file_name()),
        product: product.into(),
    })
}

/// Whether the current user can open a hidraw node for reading and writing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// The node opened successfully.
    Ok,
    /// The node could not be opened for reading and writing.
    Denied,
    /// The node no longer exists.
    Missing,
}

/// Try opening a device node, then close it without reading or writing.
pub fn access(node: &Path) -> Access {
    match OpenOptions::new().read(true).write(true).open(node) {
        Ok(_) => Access::Ok,
        Err(error) if error.kind() == ErrorKind::NotFound => Access::Missing,
        Err(_) => Access::Denied,
    }
}
