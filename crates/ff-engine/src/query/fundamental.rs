use std::path::Path;

use ff_core::{CommandError, Pitch, Project, pitch_name};
use ff_dsp::{Fundamental, estimate_fundamental};
use serde_json::{Value, json};

use crate::media::{self, probe::Target};

pub(super) fn file(file: &Path) -> Result<Value, CommandError> {
    let pcm = media::decode(file)?;
    let mut reply = reading(estimate_fundamental(&pcm.frames, pcm.rate));
    reply["file"] = json!(media::file_name(file));
    Ok(reply)
}

pub(super) fn detect(
    project: &Project,
    path: Option<&Path>,
    id: &str,
    pad: Option<Pitch>,
) -> Result<Value, CommandError> {
    let target = Target::resolve(project, id, pad)?;
    let mut reply = reading(target.measure(project, path)?);
    reply["target"] = json!(id);
    if let Target::Instrument { pad, pitch, .. } = target {
        reply["probe_note"] = json!(pitch_name(pitch.midi()));
        if let Some(pad) = pad {
            reply["pad"] = json!(pitch_name(pad.note.midi()));
        }
    }
    Ok(reply)
}

fn reading(estimate: Option<Fundamental>) -> Value {
    let Some(Fundamental { hz, confidence }) = estimate else {
        return json!({"hz": null, "note": null, "cents": null, "confidence": 0.0});
    };
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = midi.round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the offline search is within MIDI range"
    )]
    let note = pitch_name(nearest as u8);
    json!({"hz": hz, "note": note, "cents": 100.0 * (midi - nearest), "confidence": confidence})
}
