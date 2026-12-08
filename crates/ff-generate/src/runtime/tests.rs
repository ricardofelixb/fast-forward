use std::ffi::OsStr;

use super::{Source, select};

#[test]
fn runtime_selection_checks_platform_visibility_driver_and_override() {
    for (os, arch) in [("macos", "x86_64"), ("linux", "aarch64")] {
        assert_eq!(
            select(os, arch, None, None, || unreachable!()),
            Source::Unsupported
        );
    }
    for hidden in ["", "-1", "-1,0"] {
        let visible = Some(OsStr::new(hidden));
        assert_eq!(
            select("linux", "x86_64", None, visible, || unreachable!()),
            Source::Cpu
        );
    }
    assert_eq!(select("linux", "x86_64", None, None, || false), Source::Cpu);
    assert_eq!(select("linux", "x86_64", None, None, || true), Source::Cuda);
    let path = OsStr::new("/custom/libonnxruntime.so");
    assert_eq!(
        select("linux", "aarch64", Some(path), None, || unreachable!()),
        Source::Override(path)
    );
}
