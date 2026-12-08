use std::ffi::OsStr;

use super::{Source, select};
use crate::{Backend, Progress, Request, STABLE_AUDIO_3_MEDIUM};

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

#[test]
#[ignore = "requires the NVIDIA driver, cached SA3 assets and CUDA_VISIBLE_DEVICES=99"]
fn unavailable_cuda_uses_cpu_in_the_same_process() {
    let request = Request {
        prompt: "kick drum",
        seconds: 0.1,
        seed: 42,
        negative_prompt: None,
        cfg: None,
    };
    let mut fallbacks = 0;
    let audio = crate::generate(STABLE_AUDIO_3_MEDIUM.id, &request, |event| {
        fallbacks += u32::from(matches!(event, Progress::CpuFallback(_)));
    })
    .unwrap();
    assert_eq!(audio.backend, Backend::Cpu);
    assert_eq!(fallbacks, 1);
}
