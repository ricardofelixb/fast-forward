use crate::{CommandError, Kit, Pitch};

const HOLD_MS: u32 = 120;
const STEP_MS: u32 = 250;

/// One hit in a kit audition, in time relative to the audition start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitHit {
    /// Time of the hit in milliseconds.
    pub start_ms: u32,
    /// Duration before releasing the note, in milliseconds.
    pub length_ms: u32,
    /// Receive note, not the pitch sent to the mapped graph.
    pub note: Pitch,
    /// MIDI velocity.
    pub velocity: u8,
}

/// A validated single hit or fixed two-second kit phrase, independent of project tempo.
#[derive(Clone, Copy, Debug)]
pub struct KitPreview(Rhythm);

#[derive(Clone, Copy, Debug)]
enum Rhythm {
    Single(Pitch),
    Phrase([Pitch; 3]),
}

impl KitPreview {
    /// Builds the audition recipe for a kit. Missing kick, snare and hat roles take
    /// the next populated receive note in order, starting again when needed.
    ///
    /// # Errors
    /// Returns an error for an empty kit or a selected receive note with no pad.
    pub fn new(kit: &Kit, selected: Option<Pitch>) -> Result<Self, CommandError> {
        let pads = kit.pads();
        let Some(first) = pads.first() else {
            return Err(CommandError::new(
                "empty_kit",
                format!("Kit {:?} has no pads.", kit.name()),
                "Use fast-forward kit pad set to map a patch to a receive note.",
            ));
        };
        if let Some(note) = selected {
            kit.pad_index(note)?;
            return Ok(Self(Rhythm::Single(note)));
        }
        let mut fallback = pads.iter().cycle();
        let roles = [36, 38, 42].map(|role| {
            pads.iter()
                .find(|pad| pad.note.midi() == role)
                .unwrap_or_else(|| fallback.next().unwrap_or(first))
                .note
        });
        Ok(Self(Rhythm::Phrase(roles)))
    }

    /// Duration of the recipe before any release tails.
    pub fn duration_ms(self) -> u32 {
        match self.0 {
            Rhythm::Single(_) => HOLD_MS,
            Rhythm::Phrase(_) => 8 * STEP_MS,
        }
    }

    /// Iterates hits in time order, keeping only the loudest coincident hit on a pad.
    pub fn hits(self) -> impl Iterator<Item = KitHit> {
        (0..self.duration_ms().div_ceil(STEP_MS)).flat_map(move |step| {
            let hit = |note, velocity| KitHit {
                start_ms: step * STEP_MS,
                length_ms: HOLD_MS,
                note,
                velocity,
            };
            match self.0 {
                Rhythm::Single(note) => [Some(hit(note, 100)), None],
                Rhythm::Phrase([kick, snare, hat]) => {
                    let drum = match step % 4 {
                        0 => Some(kick),
                        2 => Some(snare),
                        _ => None,
                    };
                    [
                        drum.map(|note| hit(note, 100)),
                        (drum != Some(hat)).then(|| hit(hat, 80)),
                    ]
                }
            }
            .into_iter()
            .flatten()
        })
    }
}
