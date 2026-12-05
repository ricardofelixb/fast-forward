//! Check both sides of the real-time allocation contract.
#![forbid(unsafe_code)]

use allocation_counter::measure;
use ff_core::{Command, Document, Project};
use ff_engine::live::{LiveEngine, TransportCommand};

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

#[test]
fn callback_neither_allocates_nor_frees_with_edit_traffic() {
    let mut document = Document::new(Project::new("realtime"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut document, "loop set", &["0", "4"]);
    edit(&mut document, "loop on", &[]);
    let base = document.project().clone();
    edit(&mut document, "track volume", &["t1", "-6"]);
    edit(&mut document, "note add", &["t1", "E4", "1", "1"]);
    let value = document.project().clone();
    edit(&mut document, "track patch", &["t1", "sub-bass"]);
    let patch = document.project().clone();
    edit(&mut document, "track add", &["keys", "--patch", "keys"]);
    let layout = document.project().clone();

    let (mut engine, mut input) = LiveEngine::new(&base, 48_000);
    let mut midi = input.midi_router();
    let mut out = [0.0; 128];
    input.click(true);
    input.transport(TransportCommand::Play);
    engine.process(&mut out);
    let _warmup = measure(|| engine.process(&mut out));
    for i in 0..10_000 {
        if i % 16 == 0 {
            let project = [&base, &value, &patch, &layout][i / 16 % 4];
            input.update(project);
        }
        if i % 2 == 0 {
            midi.handle(&[0x90, 67, 90]);
        } else {
            midi.handle(&[0x80, 67, 0]);
        }
        let count = measure(|| engine.process(&mut out));
        assert_eq!(count.count_total, 0, "allocation in callback {i}");
        // With no allocations, a free can only decrease the net count.
        assert_eq!(count.count_current, 0, "free in callback {i}");
        input.reclaim();
    }
}
