use std::{env, fs, process};

// Each child owns a fresh catalog and fresh fixture counters.
pub(crate) fn in_fixture(test: &str) -> bool {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_some() {
        return true;
    }
    let plugins = tempfile::tempdir().expect("temporary plugin directory");
    fs::write(plugins.path().join("fixture-live.clap"), b"").expect("mock discovery entry");
    let output = process::Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", test])
        .env(ROOT, plugins.path())
        .env_remove("DISPLAY")
        .output()
        .expect("run isolated fixture test");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
