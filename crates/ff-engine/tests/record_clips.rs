//! Record across clip boundaries with a deterministic sample clock.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Clip, Command, Document, Project};
use ff_engine::{
    live::{EngineInput, LiveEngine, TransportCommand},
    midi::MidiRouter,
};

// At 120 BPM and 48 kHz, each beat takes 24,000 frames.
const BEAT: usize = 24_000;
const BLOCK: usize = 256;

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn project() -> Document {
    let mut document = Document::new(Project::new("record clips"));
    edit(&mut document, "track add", &["lead", "--patch", "init"]);
    edit(&mut document, "tempo set", &["120"]);
    document
}

struct Take {
    document: Document,
    engine: LiveEngine,
    input: EngineInput,
    midi: MidiRouter,
    frame: usize,
}

impl Take {
    fn new(document: Document) -> Self {
        let (engine, mut input) = engine::new(document.project(), 48_000);
        let midi = input.midi_router();
        Self {
            document,
            engine,
            input,
            midi,
            frame: 0,
        }
    }

    fn until(&mut self, frame: usize) -> bool {
        assert!(frame >= self.frame);
        let mut out = [0.0; BLOCK * 2];
        let mut audible = false;
        while self.frame < frame {
            let block = (frame - self.frame).min(BLOCK);
            let out = &mut out[..block * 2];
            self.engine.process(out);
            audible |= out.iter().any(|sample| sample.abs() > 1e-6);
            self.frame += block;
        }
        audible
    }

    fn key_at(&mut self, frame: usize, pitch: u8) {
        // MIDI is timestamped one callback earlier, at the beat the player heard.
        self.until(frame + BLOCK);
        self.midi.handle(&[0x90, pitch, 90]);
        self.until(frame + BLOCK + BEAT / 4);
        self.midi.handle(&[0x80, pitch, 0]);
        self.until(self.frame + BLOCK);
    }

    fn finish(&mut self) {
        assert!(self.input.record());
        self.until(self.frame + BLOCK);
        assert!(
            self.input
                .commit_recording(&mut self.document)
                .expect("take commits")
        );
    }

    fn clips(&self) -> &[Clip] {
        self.document.project().tracks()[0].clips()
    }
}

#[test]
fn a_take_on_empty_timeline_creates_one_clip_and_undo_removes_it() {
    let mut take = Take::new(project());
    assert!(take.input.record());
    take.key_at(BEAT, 60);
    take.key_at(5 * BEAT / 2, 67);
    take.finish();

    assert_eq!(take.clips().len(), 1);
    let clip = &take.clips()[0];
    assert_eq!(clip.start().beats(), 0.0);
    assert_eq!(clip.length().beats(), 4.0);
    assert_eq!(clip.notes().len(), 2);
    assert_eq!(clip.notes()[0].start().beats(), 1.0);
    assert_eq!(clip.notes()[1].start().beats(), 2.5);
    take.document.undo().unwrap();
    assert_eq!(take.clips(), []);
}

#[test]
fn a_take_inside_a_clip_keeps_its_bounds() {
    let mut document = project();
    edit(&mut document, "clip add", &["t1", "0", "8"]);
    let before = document.project().tracks()[0].clips().to_vec();
    let mut take = Take::new(document);
    assert!(take.input.record());
    take.key_at(BEAT, 60);
    take.key_at(5 * BEAT / 2, 67);
    take.finish();

    assert_eq!(take.clips().len(), 1);
    let clip = &take.clips()[0];
    assert_eq!(clip.id(), before[0].id());
    assert_eq!(clip.start().beats(), 0.0);
    assert_eq!(clip.length().beats(), 8.0);
    assert_eq!(clip.notes().len(), 2);
    take.document.undo().unwrap();
    assert_eq!(take.clips(), before);
}

#[test]
fn a_take_just_past_a_clip_grows_it_and_undo_restores_it() {
    let mut document = project();
    edit(&mut document, "clip add", &["t1", "0", "4"]);
    let before = document.project().tracks()[0].clips().to_vec();
    let mut take = Take::new(document);
    assert!(take.input.record());
    take.key_at(BEAT, 60);
    take.key_at(11 * BEAT / 2, 67);
    take.finish();

    assert_eq!(take.clips().len(), 1);
    let clip = &take.clips()[0];
    assert_eq!(clip.id(), before[0].id());
    assert_eq!(clip.start().beats(), 0.0);
    assert_eq!(clip.length().beats(), 8.0);
    assert_eq!(clip.notes().len(), 2);
    assert_eq!(clip.notes()[1].start().beats(), 5.5);
    take.document.undo().unwrap();
    assert_eq!(take.clips(), before);
}

#[test]
fn one_take_can_create_two_clips_with_consecutive_note_ids() {
    let mut document = project();
    edit(&mut document, "track add", &["bass"]);
    edit(&mut document, "note add", &["t2", "C3", "0", "1"]);
    let first_id = document.project().next_note_number();
    let mut take = Take::new(document);
    assert!(take.input.record());
    take.key_at(BEAT, 60);
    take.key_at(13 * BEAT, 67);
    take.finish();

    assert_eq!(take.clips().len(), 2);
    for (clip, (bar, id)) in take
        .clips()
        .iter()
        .zip([(0.0, first_id), (12.0, first_id + 1)])
    {
        assert_eq!(clip.start().beats(), bar);
        assert_eq!(clip.length().beats(), 4.0);
        assert_eq!(clip.notes().len(), 1);
        assert_eq!(clip.notes()[0].id(), format!("n{id}"));
    }
    take.document.undo().unwrap();
    assert_eq!(take.clips(), []);
    assert_eq!(take.document.project().tracks()[1].notes().len(), 1);
}

fn looped_clip() -> Document {
    let mut document = project();
    edit(&mut document, "clip add", &["t1", "0", "4"]);
    edit(&mut document, "clip loop", &["c1", "4"]);
    document
}

#[test]
fn a_key_in_the_third_pass_is_stored_in_the_first_and_heard_in_the_fourth() {
    let document = looped_clip();
    let before = document.project().tracks()[0].clips().to_vec();
    let mut take = Take::new(document);
    assert!(take.input.record());
    take.key_at(9 * BEAT, 60);
    take.finish();

    assert_eq!(take.clips().len(), 1);
    let clip = &take.clips()[0];
    assert_eq!(clip.id(), before[0].id());
    assert_eq!(clip.loops(), 4);
    assert_eq!(clip.notes().len(), 1);
    assert_eq!(clip.notes()[0].start().beats(), 1.0);
    take.until(25 * BEAT / 2);
    assert!(!take.until(13 * BEAT));
    assert!(take.until(13 * BEAT + BLOCK));
    take.document.undo().unwrap();
    assert_eq!(take.clips(), before);
}

#[test]
fn publishing_a_song_loop_pass_in_a_clip_repeat_keeps_the_preview_once() {
    fn after_wrap() -> Take {
        let mut document = looped_clip();
        edit(&mut document, "loop set", &["8", "12"]);
        edit(&mut document, "loop on", &[]);
        let mut take = Take::new(document);
        take.input
            .transport(TransportCommand::Seek(8.0.try_into().expect("valid seek")));
        assert!(take.input.record());
        take.midi.handle(&[0x90, 60, 90]);
        take.until(12_032);
        take.midi.handle(&[0x80, 60, 0]);
        take.midi.handle(&[0x90, 67, 90]);
        take.until(12_544);
        take.midi.handle(&[0x80, 67, 0]);
        // Start the preview mid-callback at the wrap, then publish while it sounds.
        take.until(4 * BEAT + BLOCK / 2);
        take
    }

    let (mut published, mut delayed) = (after_wrap(), after_wrap());
    assert!(
        published
            .input
            .commit_recording(&mut published.document)
            .unwrap()
    );
    assert_eq!(published.clips()[0].notes().len(), 2);
    assert_eq!(delayed.clips()[0].notes(), []);
    let (mut actual, mut reference) = ([0.0; BLOCK * 2], [0.0; BLOCK * 2]);
    let mut later_onset = false;
    for block in 0..56 {
        let allocations = allocation_counter::measure(|| published.engine.process(&mut actual));
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.count_current, 0);
        delayed.engine.process(&mut reference);
        assert!(
            actual.map(f32::to_bits) == reference.map(f32::to_bits),
            "publishing changed playback in block {block}"
        );
        if block >= 46 {
            later_onset |= actual.iter().any(|sample| sample.abs() > 1e-6);
        }
    }
    assert!(later_onset);
}

#[test]
fn an_adopted_preview_releases_at_the_clip_end_but_is_stored_whole() {
    let mut document = looped_clip();
    edit(&mut document, "loop set", &["12", "17"]);
    edit(&mut document, "loop on", &[]);
    let mut take = Take::new(document);
    take.input
        .transport(TransportCommand::Seek(12.0.try_into().unwrap()));
    assert!(take.input.record());
    // Hold from beat 15.5 to 16.5, past the last clip pass but inside the song loop.
    let onset = 7 * BEAT / 2;
    take.until(onset + BLOCK);
    take.midi.handle(&[0x90, 60, 90]);
    take.until(onset + BEAT + BLOCK);
    take.midi.handle(&[0x80, 60, 0]);
    take.until(5 * BEAT + onset + BLOCK);
    assert!(take.input.commit_recording(&mut take.document).unwrap());
    let note = &take.clips()[0].notes()[0];
    assert_eq!(note.start().beats(), 3.5);
    assert_eq!(note.length().beats(), 1.0);

    let clip_end = 9 * BEAT;
    take.until(clip_end - BLOCK);
    assert!(
        take.until(clip_end),
        "the note was cut before the clip ended"
    );
    // The init patch's 0.15 s release has faded by here, before the stored end.
    take.until(clip_end + 2 * BEAT / 5);
    assert!(!take.until(clip_end + BEAT / 2));
}
