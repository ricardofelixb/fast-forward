use std::{env, fs, process};

pub(crate) fn in_fixture(test: &str, entry: &str) -> bool {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_some() {
        return true;
    }
    let plugins = tempfile::tempdir().expect("temporary catalog");
    fs::write(plugins.path().join(entry), b"").expect("fixture entry");
    let child = process::Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", test])
        .env(ROOT, plugins.path())
        .output()
        .expect("isolated owner process");
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    false
}
