use ff_core::{Clip, Mode, Project, Root, Scale};
use ff_dsp::{
    AudioPool, Chroma, KeyEstimate, MIN_KEY_CONFIDENCE, Pcm, SAMPLE_RATE, chroma, estimate_key,
    frames,
};

pub(crate) fn estimated_scale(root: u8, minor: bool) -> Scale {
    Scale {
        root: Root::from_pitch_class(root),
        mode: if minor { Mode::Minor } else { Mode::Major },
    }
}

pub(crate) fn confident_scale(estimate: Option<&KeyEstimate>) -> Option<Scale> {
    estimate
        .filter(|key| key.confidence >= MIN_KEY_CONFIDENCE)
        .map(|key| estimated_scale(key.root, key.minor))
}

pub(crate) fn tuning_cents(chroma: &Chroma) -> i8 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "tuning is rounded in [-50, 50)"
    )]
    let cents = chroma.tuning_cents as i8;
    cents
}

pub(super) fn clip_frames<'a>(pcm: &'a Pcm, clip: &Clip, tempo: f64) -> &'a [[f32; 2]] {
    let Some(audio) = clip.audio() else {
        return &[];
    };
    let seconds_per_beat = 60.0 / tempo;
    let start = clip.start().beats();
    let end = clip.pass_boundary(1).beats();
    // Round the timeline boundaries as playback does, not the duration alone.
    let length =
        frames(end * seconds_per_beat, pcm.rate) - frames(start * seconds_per_beat, pcm.rate);
    let offset =
        frames(audio.offset() * audio.duration_scale(tempo), pcm.rate).min(pcm.frames.len());
    &pcm.frames[offset..offset.saturating_add(length).min(pcm.frames.len())]
}

pub(crate) fn note_bins<'a>(clips: impl Iterator<Item = &'a Clip>) -> [f64; 12] {
    let mut bins = [0.0; 12];
    for clip in clips {
        let full = f64::from(clip.loops() - 1);
        for note in clip.notes() {
            let start = note.start().beats() - clip.start().beats();
            let held = |end: f64| (end - start).clamp(0.0, note.length().beats());
            bins[usize::from(note.pitch().midi() % 12)] +=
                full * held(clip.length().beats()) + held(clip.last_pass_length().beats());
        }
    }
    bins
}

pub(crate) fn audio_frames<'a>(
    pool: &'a AudioPool,
    project: &Project,
    clip: &Clip,
) -> &'a [[f32; 2]] {
    let tempo = project.tempo();
    clip.audio()
        .and_then(|audio| pool.clip(audio, tempo))
        .map_or(&[], |pcm| clip_frames(pcm, clip, tempo))
}

pub(crate) fn audio_key(
    pool: &AudioPool,
    project: &Project,
    clips: &[&Clip],
) -> Option<(KeyEstimate, Chroma)> {
    let chroma = match clips {
        [] => return None,
        [clip] => chroma(audio_frames(pool, project, clip), SAMPLE_RATE),
        _ => {
            let passes: Vec<_> = clips
                .iter()
                .flat_map(|clip| audio_frames(pool, project, clip).iter().copied())
                .collect();
            chroma(&passes, SAMPLE_RATE)
        }
    }?;
    Some((estimate_key(&chroma.bins)?, chroma))
}
