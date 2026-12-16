//! Track automation over song time.

use ff_core::{AutomationScale, Command, Document, Project};
use serde_json::{Value, json};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Value {
    let command = Command::parse_text(name, args).expect("valid test arguments");
    serde_json::to_value(doc.execute(command).expect("valid test edit"))
        .expect("outcome serializes")
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &["lead"]);
    doc
}

#[test]
fn sets_points_in_tick_order_on_note_and_audio_tracks() {
    let mut doc = song();
    edit(&mut doc, "track add", &["drums", "--audio"]);
    for track in ["t1", "t2"] {
        edit(&mut doc, "automation set", &[track, "volume", "32", "-60"]);
        edit(&mut doc, "automation set", &[track, "volume", "0", "0"]);
        let result = edit(
            &mut doc,
            "automation set",
            &[track, "volume", "32.0001", "6"],
        );
        assert_eq!(
            result,
            json!({"track": track, "lane": {
                "target": "volume", "enabled": true, "points": [
                    {"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": 6.0}
                ]
            }})
        );
        assert_eq!(
            doc.project().track(track).unwrap().automation()[0]
                .points()
                .len(),
            2
        );
    }
}

#[test]
fn removal_and_half_open_clear_leave_only_nonempty_lanes() {
    let mut doc = song();
    for beat in ["0", "8", "16", "24", "32"] {
        edit(&mut doc, "automation set", &["t1", "volume", beat, "-10"]);
    }
    let clear = |doc: &mut Document, bounds: &[&str]| {
        edit(
            doc,
            "automation clear",
            &[&["t1", "volume"][..], bounds].concat(),
        )
    };
    let range = clear(&mut doc, &["--from", "8", "--to", "24"]);
    assert_eq!(
        range["lane"]["points"],
        json!([
            {"beat": 0.0, "value": -10.0}, {"beat": 24.0, "value": -10.0}, {"beat": 32.0, "value": -10.0}
        ])
    );
    let head = clear(&mut doc, &["--to", "24"]);
    assert_eq!(head["lane"]["points"].as_array().unwrap().len(), 2);
    let tail = clear(&mut doc, &["--from", "32"]);
    assert_eq!(
        tail["lane"]["points"],
        json!([{"beat": 24.0, "value": -10.0}])
    );
    assert!(edit(&mut doc, "automation remove", &["t1", "volume", "24"])["lane"].is_null());
    edit(&mut doc, "automation set", &["t1", "volume", "0", "0"]);
    edit(&mut doc, "automation set", &["t1", "volume", "32", "-60"]);
    let removed = edit(&mut doc, "automation remove", &["t1", "volume", "0"]);
    assert_eq!(
        removed["lane"]["points"],
        json!([{"beat": 32.0, "value": -60.0}])
    );
    assert_eq!(clear(&mut doc, &[]), json!({"track": "t1", "lane": null}));
    assert_eq!(doc.project().tracks()[0].automation(), []);
}

#[test]
fn refusals_make_no_edit_or_undo_step() {
    let mut doc = song();
    edit(&mut doc, "automation set", &["t1", "volume", "0", "0"]);
    edit(&mut doc, "track add", &["bass"]);
    let before = doc.project().clone();
    let history = doc.history_depths();
    let revision = doc.revision();
    for (name, args, code, message) in [
        (
            "set",
            &["t1", "nosuch", "0", "0"][..],
            "unknown_target",
            "nosuch",
        ),
        (
            "set",
            &["t1", "volume", "0", "-61"],
            "invalid_value",
            "volume automation takes -60 to 6 dB",
        ),
        (
            "set",
            &["t1", "volume", "0", "NaN"],
            "invalid_value",
            "expected a finite decimal",
        ),
        (
            "set",
            &["t1", "volume", "-0.0001", "0"],
            "invalid_beat",
            "beat",
        ),
        (
            "remove",
            &["t1", "volume", "16"],
            "no_point",
            "t1 volume has no point at beat 16",
        ),
        (
            "clear",
            &["t1", "volume", "--from", "8", "--to", "24"],
            "no_point",
            "t1 volume",
        ),
        (
            "clear",
            &["t1", "volume", "--to", "0"],
            "no_point",
            "t1 volume",
        ),
        (
            "remove",
            &["t2", "volume", "0"],
            "no_lane",
            "t2 has no volume automation",
        ),
        (
            "clear",
            &["t2", "volume"],
            "no_lane",
            "t2 has no volume automation",
        ),
    ] {
        let error = Command::parse_text(&format!("automation {name}"), args)
            .and_then(|cmd| doc.execute(cmd))
            .unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert!(error.message().contains(message), "{error}");
        if code == "unknown_target" {
            assert!(error.hint().contains("fast-forward automation targets t1"));
        }
        assert_eq!(doc.project(), &before);
        assert_eq!(doc.history_depths(), history);
        assert_eq!(doc.revision(), revision);
    }
}

#[test]
fn clip_and_base_edits_do_not_touch_lanes() {
    let mut doc = song();
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    let fade = edit(&mut doc, "automation set", &["t1", "volume", "32", "-60"]);
    for (name, args) in [
        ("clip move", &["c1", "4", "--track", "t2"][..]),
        ("clip copy", &["c1", "8", "--track", "t1"]),
        ("clip loop", &["c2", "2"]),
        ("clip remove", &["c2"]),
        ("track volume", &["t1", "-12"]),
        ("track patch", &["t1", "init"]),
    ] {
        edit(&mut doc, name, args);
        assert_eq!(
            serde_json::to_value(&doc.project().tracks()[0].automation()[0]).unwrap(),
            fade["lane"]
        );
        assert_eq!(doc.project().tracks()[1].automation(), []);
    }
    let before = doc.project().clone();
    edit(&mut doc, "track remove", &["t1"]);
    assert_eq!(doc.project().tracks().len(), 1);
    let survivor = doc.project().track("t1").unwrap();
    assert_eq!(survivor.name(), "bass");
    assert_eq!(survivor.automation(), []);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn every_lane_edit_undoes_and_redoes_in_one_step() {
    let mut doc = song();
    edit(&mut doc, "automation set", &["t1", "volume", "0", "0"]);
    for (name, args) in [
        ("automation set", &["t1", "volume", "32", "-60"][..]),
        ("automation remove", &["t1", "volume", "0"]),
        ("automation clear", &["t1", "volume"]),
    ] {
        let before = doc.project().clone();
        let (undo, _) = doc.history_depths();
        edit(&mut doc, name, args);
        let after = doc.project().clone();
        assert_eq!(doc.history_depths(), (undo + 1, 0));
        doc.undo().unwrap();
        assert_eq!(doc.project(), &before);
        doc.redo().unwrap();
        assert_eq!(doc.project(), &after);
    }
}

#[test]
fn a_lane_batch_undoes_in_one_step_or_applies_nothing() {
    let mut doc = song();
    let before = doc.project().clone();
    let commands = || {
        [0, 8, 32].map(|beat| {
            Command::parse_wire(json!({"cmd": "automation set", "args": {
                "track": "t1", "target": "volume", "beat": beat, "value": -10
            }}))
            .expect("valid automation set")
        })
    };
    doc.execute_batch(Vec::from(commands())).unwrap();
    assert_eq!(doc.project().tracks()[0].automation()[0].points().len(), 3);
    assert_eq!(doc.history_depths(), (2, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);

    let [first, second, _] = commands();
    let refusal = Command::parse_text("automation remove", &["t1", "volume", "16"]).unwrap();
    let revision = doc.revision();
    let error = doc.execute_batch(vec![first, second, refusal]).unwrap_err();
    assert_eq!(error.code(), "no_point");
    assert!(error.message().starts_with("line 3"));
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (1, 1));
    assert_eq!(doc.revision(), revision);
}

#[test]
fn a_lane_holds_its_ends_and_interpolates_in_db() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: None,
        patch: None,
        audio: false,
        position: None,
    })
    .unwrap();
    let mut data = serde_json::to_value(doc.project()).unwrap();
    data["tracks"][0]["automation"] = json!([
        {"target": "volume", "enabled": true, "points": [
            {"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": -60.0}
        ]},
        {"target": "future", "enabled": true, "points": [{"beat": 4.0, "value": 2.0}]}
    ]);
    let project: Project = serde_json::from_value(data).unwrap();
    let lanes = project.tracks()[0].automation();
    for (beat, expected) in [
        (-4.0, 0.0),
        (0.0, 0.0),
        (16.0, -30.0),
        (32.0, -60.0),
        (40.0, -60.0),
    ] {
        assert_eq!(lanes[0].value_at(beat, AutomationScale::Linear), expected);
        assert_eq!(lanes[1].value_at(beat, AutomationScale::Linear), 2.0);
    }
}
