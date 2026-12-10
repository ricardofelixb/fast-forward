//! Setup uses a fake pkexec and never changes the machine's rules.
#![forbid(unsafe_code)]

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use ff_kontrol::{
    models::Model,
    setup::{Installed, RULE, RULE_NAME, Setup, install},
};
use tempfile::tempdir;

fn config(root: &Path) -> Setup {
    let rules_dir = root.join("udev rules.d");
    fs::create_dir(&rules_dir).expect("create fake rules directory");
    Setup {
        rules_dir,
        pkexec: root.join("fake pkexec"),
    }
}

fn fake_pkexec(setup: &Setup, body: &str) {
    fs::write(
        &setup.pkexec,
        format!("#!/bin/sh\nset -eu\nprintf '%s\\n' \"$@\" >> \"${{0%/*}}/arguments\"\n{body}\n"),
    )
    .expect("write fake pkexec");
    fs::set_permissions(&setup.pkexec, fs::Permissions::from_mode(0o700))
        .expect("make fake pkexec executable");
}

#[test]
fn installs_the_rule_once_and_removes_the_staged_copy() {
    let root = tempdir().unwrap();
    let setup = config(root.path());
    let rule = setup.rules_dir.join(RULE_NAME);
    fs::write(&rule, "outdated rule").unwrap();
    fake_pkexec(
        &setup,
        r#"test "$(stat -c %a "$5")" = 644
           cp -- "$5" "$6""#,
    );

    assert_eq!(install(&setup).unwrap(), Installed::Changed);
    assert_eq!(fs::read_to_string(&rule).unwrap(), RULE);
    let log = root.path().join("arguments");
    let recorded = fs::read_to_string(&log).unwrap();
    let args: Vec<_> = recorded.lines().collect();
    assert_eq!(args.len(), 6);
    assert_eq!(&args[..2], &["/bin/sh", "-c"]);
    assert_eq!(
        args[2],
        r#"install -m 0644 "$1" "$2" && udevadm control --reload-rules && udevadm trigger --subsystem-match=hidraw"#
    );
    assert_eq!(args[3], "sh");
    assert!(!Path::new(args[4]).exists());
    assert_eq!(Path::new(args[5]), rule);

    assert_eq!(install(&setup).unwrap(), Installed::Already);
    assert_eq!(fs::read_to_string(log).unwrap(), recorded);
}

#[test]
fn reports_cancellation_for_both_pkexec_codes() {
    let root = tempdir().unwrap();
    let setup = config(root.path());
    for code in [126, 127] {
        fake_pkexec(&setup, &format!("exit {code}"));
        assert_eq!(install(&setup).unwrap_err().code(), "setup_cancelled");
    }
    assert!(!setup.rules_dir.join(RULE_NAME).exists());
}

#[test]
fn reports_a_missing_pkexec() {
    let root = tempdir().unwrap();
    let setup = config(root.path());
    assert_eq!(install(&setup).unwrap_err().code(), "pkexec_missing");
}

#[test]
fn reports_helper_stderr_and_cleans_up_on_failure() {
    let root = tempdir().unwrap();
    let setup = config(root.path());
    fake_pkexec(&setup, "echo 'udev reload failed' >&2; exit 1");
    let error = install(&setup).unwrap_err();
    assert_eq!(error.code(), "setup_failed");
    assert!(error.to_string().contains("udev reload failed"));
    let log = fs::read_to_string(root.path().join("arguments")).unwrap();
    assert!(!Path::new(log.lines().nth(4).unwrap()).exists());
}

#[test]
fn rule_covers_every_supported_model() {
    for model in [Model::M32, Model::A25, Model::A49, Model::A61] {
        assert!(RULE.contains(&format!("{:04x}", model.product_id())));
    }
}
