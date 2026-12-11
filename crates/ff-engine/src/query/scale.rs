use ff_core::{CommandError, Project, Round, Scale, Track, TrackKind, pitch_name};
use serde_json::{Value, json};

pub(super) fn check(project: &Project, track: Option<&str>) -> Result<Value, CommandError> {
    let scale = project.require_scale()?;
    let mut checked = Vec::new();
    let mut skipped = Vec::new();
    if let Some(id) = track {
        checked.push(check_track(project.pitched_track(id)?, scale));
    } else {
        for track in project
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Notes)
        {
            if project.is_kit_track(track) {
                skipped.push(json!({"track": track.id(), "reason": "kit"}));
            } else {
                checked.push(check_track(track, scale));
            }
        }
    }
    Ok(json!({
        "scale": {"root": scale.root, "mode": scale.mode, "name": scale.to_string()},
        "tracks": checked, "skipped": skipped,
    }))
}

fn check_track(track: &Track, scale: Scale) -> Value {
    let off_scale: Vec<_> = track
        .clips()
        .iter()
        .flat_map(|clip| {
            clip.notes().iter().filter_map(move |note| {
                let pitch = note.pitch().midi();
                (!scale.contains(pitch)).then(|| {
                    json!({
                        "note": note.id(), "clip": clip.id(), "pitch": pitch_name(pitch),
                        "start": note.start().beats(), "length": note.length().beats(),
                        "down": pitch_name(scale.snap(pitch, Round::Down)),
                        "up": pitch_name(scale.snap(pitch, Round::Up)),
                    })
                })
            })
        })
        .collect();
    json!({"track": track.id(), "notes": track.note_count(), "off_scale": off_scale})
}
