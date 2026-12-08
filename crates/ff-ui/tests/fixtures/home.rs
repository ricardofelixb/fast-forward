//! Give tests that use the personal sound library a private home.

const LIBRARY_CHILD: &str = "FF_UI_LIBRARY_TEST_CHILD";

pub(super) fn in_temporary_home(test: &str, run: impl FnOnce()) {
    if std::env::var_os(LIBRARY_CHILD).as_deref() == Some(std::ffi::OsStr::new(test)) {
        run();
        return;
    }
    // Change the environment only for the child, not for other test threads.
    let home = tempfile::tempdir().expect("create a temporary home");
    let status = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args(["--exact", test, "--nocapture"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env(LIBRARY_CHILD, test)
        .status()
        .expect("run the test in a temporary home");
    assert!(status.success(), "{test} failed in a temporary home");
}

/// Registers a root-level integration test without spelling its name twice.
macro_rules! test_in_temporary_home {
    ($name:ident $body:block) => {
        #[test]
        fn $name() {
            $crate::home::in_temporary_home(stringify!($name), || $body);
        }
    };
}

pub(super) use test_in_temporary_home;
