//! Check discovery without loading libraries from the machine's search paths.
#![forbid(unsafe_code)]

use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use ff_clap::{Catalog, Descriptor};

fn descriptor(id: &str, name: &str, feature: &str) -> Descriptor {
    Descriptor {
        id: id.into(),
        name: name.into(),
        vendor: "Fixture vendor".into(),
        features: vec![feature.into()],
    }
}

#[test]
fn discovers_each_library_once_in_sorted_root_order() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for folder in ["first", "second", "bundles/u-he"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for file in [
        "bundles/u-he/Diva.so",
        "first/b-broken.clap",
        "first/c-effect.clap",
        "first/d-other.clap",
        "second/a-duplicate.clap",
        "second/b-last.clap",
    ] {
        fs::write(root.join(file), []).unwrap();
    }
    for (target, link) in [
        ("../bundles", "first/a-linked"),
        ("../../first", "bundles/u-he/loop"),
        ("Diva.so", "bundles/u-he/Diva.clap"),
        ("../bundles/u-he/Diva.so", "first/z-alias.clap"),
        ("../bundles/u-he/Diva.so", "second/c-alias.clap"),
        ("missing.so", "first/aa-dangling.clap"),
    ] {
        symlink(target, root.join(link)).unwrap();
    }

    let mut loaded = Vec::new();
    let catalog = Catalog::discover([root.join("first"), root.join("second")], |path| {
        let relative = path.strip_prefix(root).unwrap().to_owned();
        loaded.push(relative.clone());
        let descriptors = match relative.to_str().unwrap() {
            "first/a-linked/u-he/Diva.clap" => vec![descriptor("z.synth", "First", "instrument")],
            "first/b-broken.clap" => return None,
            "first/c-effect.clap" => vec![descriptor("ff.effect", "Effect", "audio-effect")],
            "first/d-other.clap" => vec![descriptor("z.synth", "Later sibling", "instrument")],
            "second/a-duplicate.clap" => vec![descriptor("z.synth", "Second root", "instrument")],
            "second/b-last.clap" => vec![
                descriptor("a.synth", "Last", "instrument"),
                descriptor("ff.effect", "Loses to effect", "instrument"),
            ],
            other => panic!("unexpected load: {other}"),
        };
        Some((relative, descriptors))
    });

    assert_eq!(
        loaded,
        [
            "first/a-linked/u-he/Diva.clap",
            "first/b-broken.clap",
            "first/c-effect.clap",
            "first/d-other.clap",
            "second/a-duplicate.clap",
            "second/b-last.clap",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(
        catalog.instruments().cloned().collect::<Vec<_>>(),
        [
            descriptor("a.synth", "Last", "instrument"),
            descriptor("z.synth", "First", "instrument"),
        ]
    );
    assert_eq!(
        catalog.entry("z.synth").map(PathBuf::as_path),
        Some(Path::new("first/a-linked/u-he/Diva.clap"))
    );
    assert!(catalog.entry("ff.effect").is_some());
}

#[test]
fn lists_descriptors_by_declared_kind() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = temp.path().join("fixture.clap");
    fs::write(&fixture, []).unwrap();
    let catalog = Catalog::discover([&fixture], |_| {
        let mut both = descriptor("ff.both", "Both", "audio-effect");
        both.features.push("instrument".into());
        Some((
            (),
            vec![
                descriptor("ff.fixture", "Fixture Synth", "instrument"),
                descriptor("ff.effect", "Fixture Effect", "audio-effect"),
                descriptor("ff.other", "Other", "analyzer"),
                both,
            ],
        ))
    });
    assert_eq!(
        catalog
            .instruments()
            .map(|plugin| (plugin.id.as_str(), plugin.kinds()))
            .collect::<Vec<_>>(),
        [
            ("ff.both", vec!["instrument", "effect"]),
            ("ff.fixture", vec!["instrument"]),
        ]
    );
    assert_eq!(
        catalog
            .effects()
            .map(|plugin| (plugin.id.as_str(), plugin.kinds()))
            .collect::<Vec<_>>(),
        [
            ("ff.both", vec!["instrument", "effect"]),
            ("ff.effect", vec!["effect"]),
        ]
    );
    assert!(catalog.instrument("ff.effect").is_none());
    assert!(catalog.effect("ff.effect").is_some());
    assert!(catalog.effect("ff.fixture").is_none());
}

#[test]
fn empty_and_missing_roots_return_no_descriptors() {
    let temp = tempfile::tempdir().unwrap();
    let catalog = Catalog::<()>::discover([temp.path(), &temp.path().join("missing")], |_| {
        panic!("there are no libraries to load")
    });
    assert_eq!(catalog.instruments().count(), 0);
}
