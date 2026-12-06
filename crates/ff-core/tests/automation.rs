//! Track automation over song time.

use ff_core::{Command, Document, Project};
use serde_json::json;

#[test]
fn a_lane_holds_its_ends_and_interpolates_in_db() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: None,
        patch: None,
        audio: false,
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
        assert_eq!(lanes[0].value_at(beat), expected);
        assert_eq!(lanes[1].value_at(beat), 2.0);
    }
}
