//! Automation lanes belong to tracks and follow their assigned controls.

use ff_core::{AutomationScale, Command, CommandError, Document, Project};

fn command(line: &str) -> Result<Command, CommandError> {
    let words: Vec<_> = line.split_whitespace().collect();
    let count = if words.starts_with(&["track", "insert"]) {
        3
    } else {
        2
    };
    Command::parse_text(&words[..count].join(" "), &words[count..])
}

fn edit(doc: &mut Document, line: &str) {
    doc.execute(command(line).expect("valid test arguments"))
        .expect("valid test edit");
}

fn song(patch: &str) -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, &format!("track add lead --patch {patch}"));
    doc
}

#[test]
fn stored_param_resolves_only_for_its_plugin_and_rounds_stepped_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song("pad");
    edit(&mut doc, "track plugin t1 fixture.instrument");
    doc.project().save(&path).unwrap();
    let mut input: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    input["tracks"][0]["automation"] = serde_json::json!([{
        "target": "param:1", "enabled": true, "points": [{"beat": 0, "value": 0.0}],
        "param": {"plugin": "fixture.instrument", "name": "Level", "module": "Amp",
                  "min": 0.0, "max": 3.0, "default": 1.0, "stepped": true}
    }]);
    std::fs::write(&path, input.to_string()).unwrap();
    let mut doc = Document::new(Project::load(&path).unwrap());
    let project = doc.project();
    let track = &project.tracks()[0];
    let control = project.resolve_automation_target(track, "param:1").unwrap();
    assert_eq!(
        (control.unit, control.scale, control.base),
        ("", AutomationScale::Linear, 1.0)
    );
    assert!(
        project
            .automation_targets(track)
            .any(|(name, _)| name == "param:1")
    );
    edit(&mut doc, "automation set t1 param:1 0 1.6");
    assert_eq!(
        doc.project().tracks()[0].automation()[0].points()[0].value(),
        2.0
    );
    edit(&mut doc, "automation move t1 param:1 0 --to 4 --value 2.6");
    let lanes = doc.project().tracks()[0].automation().to_vec();
    assert_eq!(lanes[0].points()[0].value(), 3.0);
    for line in ["track plugin t1 other.instrument", "track patch t1 pad"] {
        edit(&mut doc, line);
        let project = doc.project();
        let track = &project.tracks()[0];
        assert!(
            project
                .resolve_automation_target(track, "param:1")
                .is_none()
        );
        assert!(
            !project
                .automation_targets(track)
                .any(|(name, _)| name == "param:1")
        );
        assert_eq!(track.automation(), lanes);
    }
}

#[test]
fn insert_lane_survives_bypass_removal_and_plugin_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song("pad");
    edit(&mut doc, "track insert add t1 clap --plugin ff.effect");
    doc.project().save(&path).unwrap();
    let mut input: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    input["tracks"][0]["automation"] = serde_json::json!([{
        "target": "i1.param:1", "enabled": true, "points": [{"beat": 0, "value": 0.5}],
        "param": {"plugin": "ff.effect", "name": "Feedback", "module": "",
                  "min": 0.0, "max": 0.9, "default": 0.0, "stepped": false}
    }]);
    std::fs::write(&path, input.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    let resolved = |project: &Project| {
        let track = &project.tracks()[0];
        let control = project.resolve_automation_target(track, "i1.param:1");
        assert_eq!(
            project
                .automation_targets(track)
                .any(|(name, _)| name == "i1.param:1"),
            control.is_some()
        );
        control.is_some()
    };
    assert!(resolved(&project));
    project.save(&path).unwrap();
    let canonical = std::fs::read(&path).unwrap();
    Project::load(&path).unwrap().save(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), canonical);

    let mut doc = Document::new(project);
    edit(&mut doc, "track insert bypass t1 i1 on");
    assert!(resolved(doc.project()));
    edit(&mut doc, "track insert remove t1 i1");
    assert!(!resolved(doc.project()));
    assert_eq!(doc.project().tracks()[0].automation().len(), 1);

    input["tracks"][0]["inserts"][0]["clap_id"] = serde_json::json!("other.effect");
    std::fs::write(&path, input.to_string()).unwrap();
    assert!(!resolved(&Project::load(&path).unwrap()));
}

#[test]
fn discovery_follows_the_tracks_patch_and_block_order() {
    let mut doc = song("pad");
    edit(&mut doc, "track add drums --audio");
    let targets = |doc: &Document, track| {
        let project = doc.project();
        project
            .automation_targets(project.track(track).unwrap())
            .filter(|(target, _)| target == "volume" || target.ends_with(".cutoff"))
            .map(|(target, control)| (target, control.base))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        targets(&doc, "t1"),
        [
            ("volume".to_owned(), 0.0),
            ("filter1.cutoff".to_owned(), 1100.0)
        ]
    );
    assert_eq!(targets(&doc, "t2"), [("volume".to_owned(), 0.0)]);
    edit(&mut doc, "patch new mypad --from pad");
    edit(&mut doc, "block add mypad filter --id earlier");
    edit(&mut doc, "track patch t1 mypad");
    assert_eq!(
        targets(&doc, "t1"),
        [
            ("volume".to_owned(), 0.0),
            ("filter1.cutoff".to_owned(), 1100.0),
            ("earlier.cutoff".to_owned(), 2000.0)
        ]
    );
}

#[test]
fn send_targets_follow_returns_and_keep_lanes_after_removal() {
    let mut doc = song("pad");
    for line in [
        "track add drums --audio",
        "return add verb",
        "return add echo",
        "send set t2 r1 -12",
    ] {
        edit(&mut doc, line);
    }
    let project = doc.project();
    let track = project.track("t2").unwrap();
    let targets: Vec<_> = project.automation_targets(track).collect();
    assert_eq!(
        targets
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["volume", "send.r1", "send.r2", "pan"]
    );
    let volume = targets[0].1;
    for ((_, control), base) in targets[1..3].iter().zip([-12.0, -60.0]) {
        assert_eq!(*control, ff_core::AutomationTarget { base, ..volume });
    }
    let notes = project.track("t1").unwrap();
    // Sends follow the patch's cutoff and precede its other voice controls.
    assert!(
        project
            .automation_targets(notes)
            .map(|(name, _)| name)
            .take(4)
            .eq(["volume", "filter1.cutoff", "send.r1", "send.r2",])
    );

    edit(&mut doc, "automation set t2 send.r2 0 -60");
    let lanes = doc.project().tracks()[1].automation().to_vec();
    edit(&mut doc, "return remove r2");
    let project = doc.project();
    let track = project.track("t2").unwrap();
    assert_eq!(track.automation(), lanes);
    assert!(
        project
            .resolve_automation_target(track, "send.r2")
            .is_none()
    );
    let error = doc
        .execute(command("automation set t2 send.r3 0 0").unwrap())
        .unwrap_err();
    assert_eq!(error.code(), "unknown_target");
    assert!(error.hint().contains("fast-forward automation targets t2"));
}

#[test]
fn eq_band_targets_follow_insert_order_and_keep_unresolved_lanes() {
    let mut doc = song("pad");
    for line in [
        "track add mix --audio",
        "return add verb",
        "track insert add t2 eq",
        "track insert add t2 compressor",
        "track insert add t2 eq",
        "track insert move t2 i3 1",
    ] {
        edit(&mut doc, line);
    }
    let targets = |doc: &Document| {
        let project = doc.project();
        project
            .automation_targets(project.track("t2").expect("audio track"))
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    let mut expected = vec!["volume".to_owned(), "send.r1".to_owned()];
    for insert in ["i3", "i1"] {
        for band in 1..=8 {
            expected.push(format!("{insert}.band{band}.frequency"));
            expected.push(format!("{insert}.band{band}.gain"));
            // Only the peaking bands between the shelves take a Q lane.
            if (2..=7).contains(&band) {
                expected.push(format!("{insert}.band{band}.q"));
            }
        }
    }
    for control in ["threshold", "ratio", "attack", "release", "makeup"] {
        expected.push(format!("i2.{control}"));
    }
    expected.push("pan".to_owned());
    assert_eq!(targets(&doc), expected);

    edit(
        &mut doc,
        "track insert eq t2 i1 1 --frequency-hz 40 --gain-db -6",
    );
    let resolve = |doc: &Document, target| {
        doc.project()
            .resolve_automation_target(doc.project().track("t2").expect("audio track"), target)
    };
    for (target, expected) in [
        (
            "i1.band1.frequency",
            ("Hz", 20.0, 20_000.0, AutomationScale::Exponential, 40.0),
        ),
        (
            "i1.band1.gain",
            ("dB", -24.0, 24.0, AutomationScale::Linear, -6.0),
        ),
    ] {
        let control = resolve(&doc, target).unwrap();
        assert_eq!(
            (
                control.unit,
                control.min,
                control.max,
                control.scale,
                control.base
            ),
            expected
        );
        assert!(!control.stepped);
    }
    for target in [
        "i1.band0.frequency",
        "i1.band9.frequency",
        "i2.band1.frequency",
    ] {
        let error = doc
            .execute(command(&format!("automation set t2 {target} 0 40")).unwrap())
            .unwrap_err();
        assert_eq!(error.code(), "unknown_target", "{target}");
    }

    edit(&mut doc, "automation set t2 i1.band1.frequency 0 40");
    edit(&mut doc, "automation set t2 i1.band1.gain 0 -12");
    let lanes = doc.project().tracks()[1].automation().to_vec();
    edit(&mut doc, "track insert eq t2 i1 1 --shape high_pass");
    expected.retain(|target| target != "i1.band1.gain");
    assert_eq!(targets(&doc), expected);
    assert!(resolve(&doc, "i1.band1.gain").is_none());
    assert!(resolve(&doc, "i1.band1.frequency").is_some());
    edit(&mut doc, "track insert remove t2 i1");
    assert!(resolve(&doc, "i1.band1.frequency").is_none());
    assert_eq!(doc.project().tracks()[1].automation(), lanes);
}

#[test]
fn saved_eq_lanes_keep_their_range_when_the_insert_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song("pad");
    edit(&mut doc, "track insert add t1 eq");
    edit(&mut doc, "automation set t1 i1.band1.frequency 0 20");
    edit(&mut doc, "track insert remove t1 i1");
    doc.project().save(&path).unwrap();
    let project = Project::load(&path).unwrap();
    assert_eq!(
        project.tracks()[0].automation(),
        doc.project().tracks()[0].automation()
    );

    let mut input: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    input["tracks"][0]["automation"][0]["points"][0]["value"] = serde_json::json!(-1.0);
    std::fs::write(&path, input.to_string()).unwrap();
    assert!(matches!(
        Project::load(&path),
        Err(ff_core::FileError::Automation(_))
    ));
}

#[test]
fn a_filter_named_send_keeps_its_cutoff_target() {
    let mut doc = song("pad");
    for line in [
        "patch new custom --from pad",
        "block add custom filter --id send",
        "track patch t1 custom",
        "return add echo",
    ] {
        edit(&mut doc, line);
    }
    let project = doc.project();
    let track = project.track("t1").unwrap();
    let targets: Vec<_> = project
        .automation_targets(track)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        targets[..4],
        ["volume", "filter1.cutoff", "send.cutoff", "send.r1"]
    );
    assert!(targets.contains(&"send.resonance".to_owned()));
    edit(&mut doc, "automation set t1 send.cutoff 0 200");
}

#[test]
fn factory_cutoff_points_do_not_edit_or_copy_the_patch() {
    let mut doc = song("pad");
    let before = doc.project().clone();
    edit(&mut doc, "automation set t1 filter1.cutoff 0 200");
    edit(&mut doc, "automation set t1 filter1.cutoff 32 8000");
    let project = doc.project();
    assert_eq!(project.patches(), before.patches());
    assert_eq!(project.patch("pad").unwrap(), before.patch("pad").unwrap());
    let track = project.track("t1").unwrap();
    assert_eq!(track.patch(), Some("pad"));
    let lane = &track.automation()[0];
    let scale = project
        .resolve_automation_target(track, lane.target())
        .unwrap()
        .scale;
    assert_eq!(scale, AutomationScale::Exponential);
    let midpoint = (200.0_f64 * 8000.0).sqrt();
    assert!((lane.value_at(16.0, scale) / midpoint - 1.0).abs() < 1e-9);
    for (beat, expected) in [(-1.0, 200.0), (0.0, 200.0), (32.0, 8000.0), (33.0, 8000.0)] {
        assert_eq!(lane.value_at(beat, scale), expected);
    }
}

#[test]
fn cutoff_edits_check_the_current_target_and_its_range() {
    let mut doc = song("pad");
    edit(&mut doc, "track add drums --audio");
    edit(&mut doc, "automation set t1 filter1.cutoff 0 20");
    edit(
        &mut doc,
        "automation move t1 filter1.cutoff 0 --to 2 --value 20000",
    );
    let before = doc.project().clone();
    let depth = doc.history_depths();
    for (line, code) in [
        ("automation set t1 filter1.cutoff 0 19", "invalid_value"),
        ("automation set t1 filter1.cutoff 0 20001", "invalid_value"),
        (
            "automation move t1 filter1.cutoff 2 --value 19",
            "invalid_value",
        ),
        (
            "automation move t1 filter1.cutoff 2 --value 20001",
            "invalid_value",
        ),
        (
            "automation move t1 filter1.cutoff 12 --value 19",
            "invalid_value",
        ),
        ("automation set t1 osc1.level 0 200", "invalid_value"),
        ("automation set t1 filter1.resonance 0 200", "invalid_value"),
        ("automation set t1 osc1.wave 0 1", "unknown_target"),
        ("automation set t1 nosuch.cutoff 0 200", "unknown_target"),
        ("automation set t2 filter1.cutoff 0 200", "unknown_target"),
    ] {
        let error = command(line).and_then(|cmd| doc.execute(cmd)).unwrap_err();
        assert_eq!(error.code(), code, "{line}: {error}");
        if code == "unknown_target" {
            assert!(error.hint().contains("fast-forward automation targets"));
        }
    }
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), depth);
}

#[test]
fn missing_cutoff_stays_on_the_track_and_can_be_disabled_or_deleted() {
    let mut doc = song("pad");
    edit(&mut doc, "patch new empty");
    edit(&mut doc, "automation set t1 filter1.cutoff 0 200");
    edit(&mut doc, "automation set t1 filter1.cutoff 32 8000");
    let before = doc.project().clone();
    edit(&mut doc, "track patch t1 empty");
    let missing = doc.project().clone();
    assert_eq!(
        missing.tracks()[0].automation(),
        before.tracks()[0].automation()
    );
    for line in [
        "automation set t1 filter1.cutoff 0 400",
        "automation move t1 filter1.cutoff 0 --to 1",
    ] {
        let error = doc.execute(command(line).unwrap()).unwrap_err();
        assert_eq!(error.code(), "unknown_target");
        assert!(error.hint().contains("fast-forward automation targets t1"));
    }
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();
    edit(&mut doc, "track patch t1 pad");
    assert_eq!(doc.project(), &before);
    doc.undo().unwrap();
    edit(&mut doc, "automation enable t1 filter1.cutoff off");
    assert!(!doc.project().tracks()[0].automation()[0].enabled());
    edit(&mut doc, "automation remove t1 filter1.cutoff 0");
    assert_eq!(doc.project().tracks()[0].automation()[0].points().len(), 1);
    edit(&mut doc, "automation clear t1 filter1.cutoff");
    assert_eq!(doc.project().tracks()[0].automation(), []);
}

#[test]
fn shared_patch_edits_leave_each_tracks_cutoff_lane_intact() {
    let mut doc = Document::new(Project::new("song"));
    for line in [
        "patch new mypad --from pad",
        "track add lead --patch mypad",
        "track add bass --patch mypad",
        "automation set t1 filter1.cutoff 0 200",
        "automation set t2 filter1.cutoff 0 8000",
        "patch rename mypad shared",
    ] {
        edit(&mut doc, line);
    }
    assert!(
        doc.execute(command("patch remove shared").unwrap())
            .unwrap_err()
            .message()
            .contains("used by t1")
    );
    let before = doc.project().clone();
    assert_ne!(
        before.tracks()[0].automation(),
        before.tracks()[1].automation()
    );
    for (line, resolved) in [
        ("block remove shared filter1", false),
        ("block add shared osc --id filter1", false),
        ("block remove shared filter1", false),
        ("block add shared filter --id filter1", true),
    ] {
        edit(&mut doc, line);
        for (track, original) in doc.project().tracks().iter().zip(before.tracks()) {
            assert!(
                before
                    .resolve_automation_target(original, "filter1.cutoff")
                    .is_some()
            );
            assert_eq!(
                doc.project()
                    .resolve_automation_target(track, "filter1.cutoff")
                    .is_some(),
                resolved
            );
            assert_eq!(track.automation(), original.automation());
        }
    }
}
