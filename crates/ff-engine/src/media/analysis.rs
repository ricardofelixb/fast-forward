use ff_core::{Clip, Project};
use ff_dsp::{AudioPool, Chroma, KeyEstimate, Pcm, SAMPLE_RATE, chroma, estimate_key, frames};

pub(crate) fn clip_frames<'a>(pcm: &'a Pcm, clip: &Clip, seconds_per_beat: f64) -> &'a [[f32; 2]] {
    let Some(audio) = clip.audio() else {
        return &[];
    };
    let start = clip.start().beats();
    let end = start + clip.length().beats();
    // Round the timeline boundaries as playback does, not the duration alone.
    let length =
        frames(end * seconds_per_beat, pcm.rate) - frames(start * seconds_per_beat, pcm.rate);
    let offset = frames(audio.offset(), pcm.rate).min(pcm.frames.len());
    &pcm.frames[offset..offset.saturating_add(length).min(pcm.frames.len())]
}

pub(crate) fn note_bins<'a>(clips: impl Iterator<Item = &'a Clip>) -> [f64; 12] {
    let mut bins = [0.0; 12];
    for clip in clips {
        for note in clip.notes() {
            bins[usize::from(note.pitch().midi() % 12)] +=
                note.length().beats() * f64::from(clip.loops());
        }
    }
    bins
}

pub(crate) fn audio_frames<'a>(
    pool: &'a AudioPool,
    project: &Project,
    clip: &Clip,
) -> &'a [[f32; 2]] {
    clip.audio()
        .and_then(|audio| pool.get(audio.file()))
        .map_or(&[], |pcm| clip_frames(pcm, clip, 60.0 / project.tempo()))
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
