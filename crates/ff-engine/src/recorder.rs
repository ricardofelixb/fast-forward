//! Pass boundaries cross the same ring as note events, in transport order.

use ff_core::{Command, CommandError, Document, Ticks};
use rtrb::{Consumer, Producer};

use crate::midi::MidiNote;

#[derive(Debug)]
pub(crate) enum Event {
    Note(MidiNote, f64),
    Wrap(f64),
    End(f64),
}

#[derive(Debug)]
pub(crate) struct Capture {
    pub(crate) send: Producer<Event>,
    pub(crate) active: bool,
    heard_on: bool,
}

impl Capture {
    pub(crate) const fn new(send: Producer<Event>) -> Self {
        Self {
            send,
            active: false,
            heard_on: false,
        }
    }

    pub(crate) fn note(&mut self, note: MidiNote, beat: f64) {
        // Always leave room for the pass boundary and a subsequent take end.
        if self.active && self.send.slots() > 2 && self.send.push(Event::Note(note, beat)).is_ok() {
            self.heard_on |= note.velocity > 0;
        }
    }

    pub(crate) fn wrap(&mut self, beat: f64) {
        if self.heard_on {
            self.send
                .push(Event::Wrap(beat))
                .expect("a captured note reserves a wrap slot");
            self.heard_on = false;
        }
    }

    pub(crate) fn end(&mut self, beat: f64) {
        if self.active {
            self.send
                .push(Event::End(beat))
                .expect("a take always reserves an end slot");
            self.active = false;
            self.heard_on = false;
        }
    }
}

#[derive(Debug)]
pub(crate) struct Recorder {
    receive: Consumer<Event>,
    pub(crate) take: Option<Take>,
}

impl Recorder {
    pub(crate) const fn new(receive: Consumer<Event>) -> Self {
        Self {
            receive,
            take: None,
        }
    }

    pub(crate) fn commit(&mut self, document: &mut Document) -> Result<bool, CommandError> {
        let revision = document.revision();
        while let Ok(event) = self.receive.pop() {
            let Some(take) = &mut self.take else { continue };
            match event {
                Event::Note(note, beat) => take.note(note, beat),
                Event::Wrap(beat) => take.commit(document, beat)?,
                Event::End(beat) => {
                    let mut take = self.take.take().expect("the take is active until End");
                    take.commit(document, beat)?;
                }
            }
        }
        Ok(document.revision() != revision)
    }
}

#[derive(Debug)]
pub(crate) struct Take {
    track: String,
    keys: [Option<(f64, u8)>; 128],
    notes: Vec<Command>,
}

impl Take {
    pub(crate) const fn new(track: String) -> Self {
        Self {
            track,
            keys: [None; 128],
            notes: Vec::new(),
        }
    }

    fn note(&mut self, note: MidiNote, beat: f64) {
        self.release(note.pitch, beat);
        if note.velocity > 0 {
            self.keys[usize::from(note.pitch)] = Some((beat, note.velocity));
        }
    }

    fn release(&mut self, midi: u8, end: f64) {
        let Some((start, vel)) = self.keys[usize::from(midi)].take() else {
            return;
        };
        let (Ok(start), Ok(end)) = (Ticks::try_from(start), Ticks::try_from(end)) else {
            return;
        };
        let length = Ticks::try_from((end.beats() - start.beats()).max(Ticks::ONE.beats()))
            .expect("the difference of two nonnegative tick positions fits in ticks");
        self.notes.push(Command::NoteAdd {
            track: self.track.clone(),
            pitch: midi
                .to_string()
                .parse()
                .expect("the parser accepts validated MIDI pitches"),
            start,
            length,
            vel,
        });
    }

    fn commit(&mut self, document: &mut Document, end: f64) -> Result<(), CommandError> {
        for pitch in 0..128 {
            self.release(pitch, end);
        }
        if !self.notes.is_empty() {
            document.execute_batch(std::mem::take(&mut self.notes))?;
        }
        Ok(())
    }
}
