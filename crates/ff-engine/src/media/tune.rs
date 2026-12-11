//! Resolve tuning against a staged project and verify instrumental edits by ear.

use std::{collections::BTreeSet, path::Path};

use ff_core::{
    Block, BlockKind, CatalogId, CatalogOrigin, Command, CommandError, Document, LIBRARY_PREFIX,
    Patch, Pitch, PreparedTune, Project, TrackKind, TuneSetting, VOICE_OUTPUT, pitch_name,
};

use super::probe::Target;

pub(super) fn prepare(
    project: &Project,
    path: Option<&Path>,
    id: &str,
    receive: Option<Pitch>,
    to: &str,
) -> Result<PreparedTune, CommandError> {
    if let Ok(track) = project.track(id)
        && let Some(reference) = track
            .patch()
            .filter(|name| name.starts_with(LIBRARY_PREFIX))
    {
        return Err(CommandError::new(
            "library_sound",
            format!("{reference} is a read-only library sound."),
            format!("Copy it into this project with fast-forward track patch {id} {reference}."),
        ));
    }
    let target = Target::resolve(project, id, receive)?;
    let (sound, sampler) = if let Target::Instrument { patch, pad, .. } = target {
        let (sound, sampler) = editable_instrument(project, id, patch, pad.is_some())?;
        (Some(sound), sampler)
    } else {
        (None, None)
    };
    let root = (to == "root")
        .then(|| project.require_scale())
        .transpose()?;
    let from_hz = target
        .measure(project, path)?
        .ok_or_else(|| {
            CommandError::new(
                "unknown_pitch",
                format!("No stable fundamental for {id}."),
                "Use fast-forward tune detect to check the sound's pitch.",
            )
        })?
        .hz;
    let midi = if let Some(scale) = root {
        nearest_root(scale.root.pitch_class(), from_hz)
    } else {
        to.parse::<Pitch>()
            .map_err(|error| {
                CommandError::new(
                    "invalid_argument",
                    format!("Invalid tune target {to:?}: {error}"),
                    "Use --to root, a note name such as D2, or a MIDI number from 0 to 127.",
                )
            })?
            .midi()
    };
    let to_hz = hz(midi);
    let cents = correction(from_hz, to_hz);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the probe and MIDI frequencies bound the correction"
    )]
    let delta_cents = if matches!(target, Target::Clip(..)) {
        if cents.abs() <= 5.0 {
            0
        } else {
            cents.round() as i32
        }
    } else {
        // At a half semitone, choose the lower sounding pitch, including for negative shifts.
        100 * (cents / 100.0 - 0.5 - 1e-12).ceil() as i32
    };
    let setting = match target {
        Target::Clip(_, clip) => TuneSetting::Clip {
            pitch_cents: clip.pitch_cents() + delta_cents,
        },
        Target::Instrument { pad: Some(pad), .. } => TuneSetting::Pad {
            kit: sound.expect("pad has a resolved kit").name.into(),
            pad_pitch: checked_midi(i32::from(pad.pitch.midi()) + delta_cents / 100)?,
        },
        Target::Instrument { patch, .. } => {
            let block = sampler.expect("a track probe was checked for a single sampler");
            let key = block
                .value("key")
                .and_then(|value| value.as_i64())
                .and_then(|key| i32::try_from(key).ok())
                .expect("a sampler key is a MIDI integer");
            TuneSetting::Sampler {
                patch: patch.name().into(),
                block: block.id().into(),
                sampler_key: checked_midi(key - delta_cents / 100)?,
            }
        }
    };
    let tune = PreparedTune {
        from_hz,
        to_note: pitch_name(midi),
        delta_cents,
        setting,
    };
    if let Some(sound) = sound
        && delta_cents != 0
    {
        check_unshared(project, sound, id, receive.is_some())?;
        check_candidate(project, path, id, receive, &tune, to_hz)?;
    }
    Ok(tune)
}

fn editable_instrument<'a>(
    project: &'a Project,
    id: &str,
    patch: &'a Patch,
    kit: bool,
) -> Result<(CatalogId<'a>, Option<&'a Block>), CommandError> {
    let reference = project
        .track(id)?
        .patch()
        .expect("the probe resolved a native instrument");
    let catalog = project.resolve_sound(reference)?.id;
    let block = if kit {
        None
    } else {
        Some(sounding_sampler(patch).ok_or_else(|| CommandError::new(
            "unsupported_target",
            format!("{id} does not have a single sounding sampler."),
            "Tune a kit pad carrying the patch, or edit the notes with fast-forward note set or scale fix.",
        ))?)
    };
    if catalog.origin != CatalogOrigin::Project {
        let kind = if kit { "kit" } else { "patch" };
        return Err(CommandError::new(
            if kit { "factory_kit" } else { "factory_patch" },
            format!("{reference} is a read-only factory {kind}."),
            copy_hint(kind, reference, id),
        ));
    }
    Ok((catalog, block))
}

fn check_candidate(
    project: &Project,
    directory: Option<&Path>,
    id: &str,
    pad: Option<Pitch>,
    tune: &PreparedTune,
    to_hz: f64,
) -> Result<(), CommandError> {
    let mut scratch = Document::new(project.clone());
    scratch.execute(Command::TuneSet {
        target: id.into(),
        pad,
        to: tune.to_note.clone(),
        resolved: Some(tune.clone()),
    })?;
    let candidate =
        Target::resolve(scratch.project(), id, pad)?.measure(scratch.project(), directory)?;
    if candidate.is_some_and(|note| {
        correction(note.hz, to_hz).abs() <= 50.0 + 1e-9
            && correction(tune.from_hz, note.hz) * f64::from(tune.delta_cents.signum()) > 1.0
    }) {
        return Ok(());
    }
    Err(CommandError::new(
        "cannot_tune",
        format!(
            "{id} does not follow the setting to within 50 cents of {}.",
            tune.to_note
        ),
        "Check with fast-forward tune detect, or record to a clip and use audio pitch.",
    ))
}

fn correction(from: f64, to: f64) -> f64 {
    1200.0 * (to / from).log2()
}

fn hz(midi: u8) -> f64 {
    440.0 * 2.0_f64.powf((f64::from(midi) - 69.0) / 12.0)
}

fn nearest_root(root: u8, from: f64) -> u8 {
    let mut best = (f64::INFINITY, root);
    for midi in (root..=127).step_by(12) {
        let distance = correction(from, hz(midi)).abs();
        if distance < best.0 - 1e-9 {
            best = (distance, midi);
        }
    }
    best.1
}

fn checked_midi(midi: i32) -> Result<Pitch, CommandError> {
    midi.to_string().parse().map_err(|_invalid_pitch| {
        CommandError::new(
            "pitch_out_of_range",
            format!("The required MIDI setting {midi} is outside 0–127."),
            "Choose a closer octave or record to audio and use fast-forward audio pitch.",
        )
    })
}

fn copy_hint(kind: &str, reference: &str, target: &str) -> String {
    format!(
        "Copy with fast-forward {kind} new mycopy --from {reference}, then assign with fast-forward track patch {target} mycopy."
    )
}

fn check_unshared(
    project: &Project,
    sound: CatalogId<'_>,
    target: &str,
    kit: bool,
) -> Result<(), CommandError> {
    let shared = |dependent: String| {
        CommandError::new(
            "shared_sound",
            format!("{} also sounds through {dependent}.", sound.name),
            copy_hint(if kit { "kit" } else { "patch" }, sound.name, target),
        )
    };
    for track in project.tracks() {
        if track.id() != target
            && track.kind() == TrackKind::Notes
            && project
                .track_sound(track)
                .is_some_and(|entry| entry.id == sound)
        {
            return Err(shared(format!("track {} ({})", track.id(), track.name())));
        }
    }
    if !kit {
        for mapping in project.kits() {
            for pad in mapping.pads() {
                if project
                    .resolve_pad(CatalogOrigin::Project, pad)
                    .is_ok_and(|(_, id)| id == sound)
                {
                    return Err(shared(format!(
                        "kit {} pad {}",
                        mapping.name(),
                        pitch_name(pad.note.midi())
                    )));
                }
            }
        }
    }
    Ok(())
}

fn sounding_sampler(patch: &Patch) -> Option<&Block> {
    let mut inputs = vec![VOICE_OUTPUT.to_owned()];
    let mut seen = BTreeSet::new();
    let mut sampler = None;
    while let Some(input) = inputs.pop() {
        if !seen.insert(input.clone()) {
            continue;
        }
        for cable in patch.cables().iter().filter(|cable| cable.to == input) {
            let (source, _) = cable.from.split_once('.')?;
            let block = patch.blocks().iter().find(|block| block.id() == source)?;
            match block.kind() {
                BlockKind::Sampler if block.sample().is_none() => (),
                BlockKind::Sampler if sampler.is_none_or(|first: &Block| first.id() == source) => {
                    sampler = Some(block);
                }
                BlockKind::Sampler
                | BlockKind::Osc
                | BlockKind::Noise
                | BlockKind::Env
                | BlockKind::Lfo => return None,
                _ => inputs.push(format!("{source}.in")),
            }
        }
    }
    sampler
}
