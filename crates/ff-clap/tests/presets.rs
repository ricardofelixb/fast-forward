//! Discover file and built-in presets from an installed CLAP entry.
#![cfg(feature = "test-synth")]
#![forbid(unsafe_code)]

use std::{env, fs, os::unix::fs::symlink, path::PathBuf};

use ff_clap::{
    ClapError, Edit, Preset, PresetLocation, PresetStatus, describe_state, edit_state, find_param,
    preset_index,
};

#[path = "support/fixture.rs"]
mod fixture;

#[test]
fn indexes_presets_once_per_plugin() {
    if !fixture::in_fixture("indexes_presets_once_per_plugin", "fixture.clap") {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap()).join("presets");
    fs::create_dir_all(root.join("1 BASS")).unwrap();
    fs::create_dir_all(root.join("2 KEYS/Nested")).unwrap();
    fs::write(root.join("1 BASS/z.ffpreset"), "Alpha").unwrap();
    fs::write(root.join("1 BASS/a.ffpreset"), "Zulu").unwrap();
    fs::write(root.join("2 KEYS/Nested/b.ffpreset"), "Keys").unwrap();
    fs::write(root.join("plain.ffpreset"), "Plain").unwrap();
    fs::write(root.join("foreign.ffpreset"), "Foreign\nff.effect").unwrap();
    fs::write(root.join("ignored.txt"), "Ignored").unwrap();
    fs::write(root.join("broken.ffpreset"), b"Bad\0Name").unwrap();
    symlink(&root, root.join("1 BASS/loop")).unwrap();

    let index = || match preset_index("ff.fixture", false).unwrap() {
        PresetStatus::Complete(index) => index,
        other => panic!("expected a completed index, got {other:?}"),
    };
    let file = |path: &str, name: &str, category: &str| {
        let path = root.join(path);
        Preset {
            name: name.into(),
            reference: path.display().to_string(),
            category: category.into(),
            collection: "On Disk".into(),
            location: PresetLocation::File(path),
            load_key: None,
            features: vec!["Fixture".into()],
            factory: false,
            user: true,
        }
    };
    let built_in = |name: &str, key: &str, collection: &str| Preset {
        name: name.into(),
        reference: format!("plugin#{key}"),
        category: "Dynamics".into(),
        collection: collection.into(),
        location: PresetLocation::Plugin,
        load_key: Some(std::ffi::CString::new(key).unwrap()),
        features: vec!["Dynamics".into()],
        factory: true,
        user: false,
    };
    let first = index();
    assert_eq!(first.skipped, 1);
    assert_eq!(
        first.presets,
        [
            file("1 BASS/z.ffpreset", "Alpha", "1 BASS"),
            file("1 BASS/a.ffpreset", "Zulu", "1 BASS"),
            file("2 KEYS/Nested/b.ffpreset", "Keys", "2 KEYS/Nested"),
            built_in("Loud", "loud", "Built-in"),
            built_in("Quiet", "quiet", "Fixture Pack"),
            file("plain.ffpreset", "Plain", "Fixture"),
        ]
    );
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(index(), first, "a second listing must not crawl again");
}

#[test]
fn headless_preset_load_saves_level_and_reports_plugin_errors() {
    if !fixture::in_fixture(
        "headless_preset_load_saves_level_and_reports_plugin_errors",
        "fixture.clap",
    ) {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap());
    let path = root.join("file#one.ffpreset");
    fs::write(&path, "Soft\nff.fixture\n0.5").unwrap();
    let load =
        |location, load_key| edit_state("ff.fixture", None, Edit::Preset { location, load_key });
    for (location, key, level) in [
        (PresetLocation::Plugin, Some(c"quiet".to_owned()), 0.25),
        (PresetLocation::File(path.clone()), None, 0.5),
    ] {
        let state = load(location, key).unwrap();
        let params = describe_state("ff.fixture", Some(&state.bytes)).unwrap();
        assert_eq!(find_param(&params, "Level").unwrap().value, level);
    }

    fs::write(&path, "Broken\nff.fixture\nnot a level").unwrap();
    assert!(matches!(
        load(PresetLocation::File(path), None),
        Err(ClapError::PresetLoadFailed(message)) if message == "invalid fixture preset level"
    ));
}

#[test]
fn effect_presets_discover_and_load_feedback() {
    if !fixture::in_fixture("effect_presets_discover_and_load_feedback", "fixture.clap") {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap()).join("presets");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("medium.ffpreset"), "Medium\nff.effect\n0.65").unwrap();
    let PresetStatus::Complete(index) = preset_index("ff.effect", false).unwrap() else {
        panic!("expected a completed effect index");
    };
    assert_eq!(
        index
            .presets
            .iter()
            .map(|preset| preset.name.as_str())
            .collect::<Vec<_>>(),
        ["Long", "Short", "Medium"]
    );
    for (preset, feedback) in index.presets.iter().zip([0.85, 0.2, 0.65]) {
        let state = edit_state(
            "ff.effect",
            None,
            Edit::Preset {
                location: preset.location.clone(),
                load_key: preset.load_key.clone(),
            },
        )
        .unwrap();
        let params = describe_state("ff.effect", Some(&state.bytes)).unwrap();
        assert_eq!(find_param(&params, "Feedback").unwrap().value, feedback);
    }
}

#[test]
fn plugin_without_a_factory_is_unsupported() {
    if !fixture::in_fixture(
        "plugin_without_a_factory_is_unsupported",
        "fixture-params.clap",
    ) {
        return;
    }
    assert!(matches!(
        preset_index("ff.fixture.no-params", true).unwrap(),
        PresetStatus::Unsupported
    ));
}
