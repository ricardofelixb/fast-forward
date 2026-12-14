use super::{Clip, Note, Track};
use crate::Ticks;

/// An allocation-free position in a track's sounding order. The default starts at the beginning.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    clip: usize,
    pass: u32,
    note: usize,
}

/// A stored note with its actual playback interval on the timeline.
#[derive(Clone, Copy, Debug)]
pub struct Sounding<'a> {
    /// The stored pitch, velocity and ID.
    pub note: &'a Note,
    /// The clip that contains the stored note.
    pub clip: &'a Clip,
    /// Zero-based pass through the clip.
    pub pass: u32,
    /// When the voice starts.
    pub start: Ticks,
    /// When the voice releases, at or before the end of this pass.
    pub end: Ticks,
}

impl Track {
    /// Returns the sounding note at the cursor, or none at the end of the track.
    pub fn sounding(&self, cursor: Cursor) -> Option<Sounding<'_>> {
        let cursor = self.nonempty(cursor);
        let clip = self.clips.get(cursor.clip)?;
        clip.sounding(clip.notes.get(cursor.note)?, cursor.pass)
    }

    /// Advances past the sounding note at the cursor.
    pub fn after(&self, cursor: Cursor) -> Cursor {
        let mut cursor = self.nonempty(cursor);
        if cursor.clip < self.clips.len() {
            cursor.note += 1;
        }
        self.nonempty(cursor)
    }

    /// Seeks to the first sounding note whose start fails a partition predicate.
    pub fn seek(&self, before: impl Fn(Ticks) -> bool) -> Cursor {
        // Only the last clip that starts before the boundary can straddle it.
        let clip = self
            .clips
            .partition_point(|clip| before(clip.start))
            .saturating_sub(1);
        let mut cursor = Cursor {
            clip,
            ..Cursor::default()
        };
        if let Some(clip) = self.clips.get(clip)
            && !clip.muted
            && let Some(last) = clip.notes.last()
        {
            // First pass whose last note is not before the boundary.
            cursor.pass = clip.partition_pass(last, &before);
            if cursor.pass < clip.loops() {
                let offset = clip.length.times(cursor.pass);
                cursor.note = clip
                    .notes
                    .partition_point(|note| before(note.start.plus(offset)));
            }
        }
        self.nonempty(cursor)
    }

    /// Finds a sounding note by ID and pass, including its possibly shortened end.
    pub fn sounding_note(&self, id: &str, pass: u32) -> Option<Sounding<'_>> {
        let (clip, note) = self.find_note(|note| note.id == id)?;
        clip.sounding(note, pass)
    }

    /// Finds a sounding note using the numeric key carried by a realtime voice.
    pub fn sounding_note_number(&self, id: u64, pass: u32) -> Option<Sounding<'_>> {
        let (clip, note) = self.find_note_number(id)?;
        clip.sounding(note, pass)
    }

    /// Finds the latest pass of a note that has started. `started` must be true for
    /// all pass starts up to the playhead and false for all later starts.
    pub fn latest_sounding_note_number(
        &self,
        id: u64,
        started: impl Fn(Ticks) -> bool,
    ) -> Option<Sounding<'_>> {
        let (clip, note) = self.find_note_number(id)?;
        clip.sounding(note, clip.partition_pass(note, started).checked_sub(1)?)
    }

    fn find_note_number(&self, id: u64) -> Option<(&Clip, &Note)> {
        self.find_note(|note| note.id.strip_prefix('n').and_then(|id| id.parse().ok()) == Some(id))
    }

    fn find_note(&self, matches: impl Fn(&Note) -> bool) -> Option<(&Clip, &Note)> {
        self.clips.iter().find_map(|clip| {
            clip.notes
                .iter()
                .find(|note| matches(note))
                .map(|note| (clip, note))
        })
    }

    fn nonempty(&self, mut cursor: Cursor) -> Cursor {
        while let Some(clip) = self.clips.get(cursor.clip) {
            if !clip.muted && cursor.pass < clip.loops() && !clip.notes.is_empty() {
                if cursor.note >= clip.notes.len() {
                    cursor.pass += 1;
                    cursor.note = 0;
                }
                if clip
                    .sounding_start(&clip.notes[cursor.note], cursor.pass)
                    .is_some()
                {
                    break;
                }
            }
            cursor = Cursor {
                clip: cursor.clip + 1,
                ..Cursor::default()
            };
        }
        cursor
    }
}

impl Clip {
    fn partition_pass(&self, note: &Note, before: impl Fn(Ticks) -> bool) -> u32 {
        let mut low = 0;
        let mut high = self.loops();
        while low < high {
            let mid = u32::midpoint(low, high);
            if self.sounding_start(note, mid).is_some_and(&before) {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    fn sounding_start(&self, note: &Note, pass: u32) -> Option<Ticks> {
        if pass >= self.loops() {
            return None;
        }
        let start = note.start.plus(self.length.times(pass));
        (start < self.end()).then_some(start)
    }

    pub(super) fn sounding<'a>(&'a self, note: &'a Note, pass: u32) -> Option<Sounding<'a>> {
        Some(Sounding {
            note,
            clip: self,
            pass,
            start: self.sounding_start(note, pass)?,
            end: note
                .end()
                .min(self.window_end())
                .plus(self.length.times(pass))
                .min(self.end()),
        })
    }
}
