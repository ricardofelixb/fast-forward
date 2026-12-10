//! Sysfs discovery and access checks without a connected keyboard.
#![forbid(unsafe_code)]

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use ff_kontrol::{
    discovery::{Access, Found, access, find},
    models::Model,
};
use tempfile::tempdir;

fn uevent(sys: &Path, node: &str, text: &str) {
    let device = sys.join("class/hidraw").join(node).join("device");
    fs::create_dir_all(&device).expect("create fake sysfs device");
    fs::write(device.join("uevent"), text).expect("write fake uevent");
}

#[test]
fn finds_supported_models_in_node_name_order() {
    let root = tempdir().unwrap();
    let sys = root.path().join("sys");
    let dev = root.path().join("dev");
    uevent(
        &sys,
        "hidraw2",
        "HID_ID=0003:000017cc:00001750\nHID_NAME=Native Instruments KOMPLETE KONTROL A61\n",
    );
    uevent(
        &sys,
        "hidraw10",
        "HID_NAME=Native Instruments KOMPLETE KONTROL M32\nHID_ID=0003:000017CC:00001860\n",
    );
    uevent(
        &sys,
        "hidraw3",
        "HID_ID=0003:00001234:00001860\nHID_NAME=Other vendor\n",
    );
    uevent(&sys, "hidraw4", "HID_ID=invalid\nHID_NAME=Broken\n");
    uevent(&sys, "hidraw5", "HID_ID=0003:000017CC:00001860\n");
    fs::create_dir_all(sys.join("class/hidraw/hidraw6/device")).unwrap();

    assert_eq!(
        find(&sys, &dev),
        [
            Found {
                model: Model::M32,
                node: dev.join("hidraw10"),
                product: "KOMPLETE KONTROL M32".into(),
            },
            Found {
                model: Model::A61,
                node: dev.join("hidraw2"),
                product: "KOMPLETE KONTROL A61".into(),
            },
        ]
    );
}

#[test]
fn checks_access_without_writing_and_reports_missing_nodes() {
    let root = tempdir().unwrap();
    let node = root.path().join("hidraw1");
    assert_eq!(access(&node), Access::Missing);
    fs::write(&node, b"unchanged").unwrap();
    assert_eq!(access(&node), Access::Ok);
    assert_eq!(fs::read(&node).unwrap(), b"unchanged");
}

#[test]
fn reports_denied_for_an_inaccessible_node() {
    let uid = Command::new("id").arg("-u").output().unwrap();
    assert!(uid.status.success());
    if uid.stdout == b"0\n" {
        return;
    }

    let root = tempdir().unwrap();
    let node = root.path().join("hidraw1");
    fs::write(&node, "").unwrap();
    fs::set_permissions(&node, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(access(&node), Access::Denied);
}
