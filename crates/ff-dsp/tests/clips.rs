//! Clip windows bound sounding notes without rewriting their stored lengths.

use ff_core::{Command, Document, Project};
use ff_dsp::render;
use serde_json::json;

#[test]
fn releases_at_next_clip_even_if_the_stored_note_is_longer() {
    let mut doc = Document::new(Project::new("clips"));
    for (command, args) in [
        ("track add", ["lead"].as_slice()),
        ("note add", &["t1", "G4", "8", "1"]),
        ("note add", &["t1", "C4", "2", "8"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let project = doc.project();
    let clipped = render(project, None);
    let mut reference = serde_json::to_value(project).unwrap();
    reference["tracks"][0]["clips"][0]["notes"][0]["length"] = json!(6);
    let shortened = render(&serde_json::from_value(reference.clone()).unwrap(), None);
    assert_eq!(clipped, shortened);

    // Let the same long note play in full, with no intervening clip boundary.
    let clips = reference["tracks"][0]["clips"].as_array_mut().unwrap();
    let next = clips.pop().unwrap();
    clips[0]["length"] = json!(12);
    clips[0]["notes"][0]["length"] = json!(8);
    clips[0]["notes"]
        .as_array_mut()
        .unwrap()
        .push(next["notes"][0].clone());
    let uncut = render(&serde_json::from_value(reference).unwrap(), None);
    let boundary = 8 * 24_000 * 2;
    assert_eq!(&clipped[..boundary], &uncut[..boundary]);
    assert_ne!(clipped[boundary..], uncut[boundary..]);
}
