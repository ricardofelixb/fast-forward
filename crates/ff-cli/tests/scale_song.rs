//! Correct a live song's scale clashes and hear the edits in the saved export.
#![forbid(unsafe_code)]

use std::{fs, path::Path};

use ff_dsp::{MIN_KEY_CONFIDENCE, chroma, estimate_fundamental, estimate_key};
use hound::{SampleFormat, WavReader, WavSpec};
use serde_json::{Value, json};

#[path = "support/kick.rs"]
mod kick;
#[path = "support/live.rs"]
mod live;
#[path = "support/tones.rs"]
mod tones;

const RATE: u32 = 48_000;
const FRAMES_PER_BEAT: usize = 24_000; // 120 BPM

fn call(root: &Path, prefix: &str, line: &str) -> Value {
    let args: Vec<_> = prefix
        .split_whitespace()
        .chain(line.split_whitespace())
        .chain(["--json"])
        .collect();
    let out = live::run(root, &args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("JSON reply")
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().expect("text reply field")
}

struct Song {
    bass: String,
    bass_clip: String,
    accidental: String,
    passing: String,
    loop_track: String,
    loop_clip: String,
    drums: String,
    kick_clip: String,
    hit: String,
}

impl Song {
    fn build(run: &impl Fn(&str) -> Value) -> Self {
        run("tempo set 120");
        run("master limiter off");
        let id = |line: &str, field: &str| text(&run(line), field).to_owned();
        let bass = id("track add Bass --patch factory:sub-bass", "track");
        let bass_clip = id(&format!("clip add {bass} 0 16"), "clip");
        for phrase in [
            "D2 0 3.75",
            "A2 4 2",
            "F2 6 3",
            "G2 9 1",
            "Bb2 10 1",
            "C3 11 1",
            "E2 12 1",
            "D2 13 2.75",
        ] {
            run(&format!("note add {bass} {phrase}"));
        }
        let accidental = id(&format!("note add {bass} D#2 15.75 0.25"), "note");
        let passing = id(&format!("note add {bass} G#2 3.75 0.25"), "note");
        let loop_track = id("track add Loop --audio", "track");
        let loop_clip = id(
            &format!("audio import ../server/loop.wav --track {loop_track} --start 24"),
            "clip",
        );
        run(&format!("clip loop {loop_clip} 2"));

        for line in [
            "patch new kick-hit",
            "block add kick-hit sampler",
            "sample set kick-hit sampler1 ../server/kick.wav",
            "cable add kick-hit sampler1.out out.in",
            "kit new beats",
            // Forward G4 to the C4-rooted sampler so the A1 fixture plays near E2.
            "kit pad set beats C2 kick-hit --pitch G4",
        ] {
            run(line);
        }
        let drums = id("track add Drums --patch beats", "track");
        let kick_clip = id(&format!("clip add {drums} 20 2"), "clip");
        let hit = id(&format!("note add {drums} C2 20 2"), "note");
        run("scale set D minor");
        Self {
            bass,
            bass_clip,
            accidental,
            passing,
            loop_track,
            loop_clip,
            drums,
            kick_clip,
            hit,
        }
    }

    fn check_report(&self, run: &impl Fn(&str) -> Value, matched: bool) {
        let report = run("scale report");
        let rows = report["rows"].as_array().expect("report rows");
        assert_eq!(rows.len(), 4, "{report}");
        for (target, agrees) in [
            (&self.bass, true),
            (&self.bass_clip, true),
            (&self.loop_track, matched),
            (&self.loop_clip, matched),
        ] {
            let row = rows
                .iter()
                .find(|row| row["target"] == *target)
                .expect("target in report");
            check_key(row, if agrees { "D minor" } else { "E minor" });
            assert_eq!(row["match"], if agrees { "same" } else { "clash" }, "{row}");
        }
        assert_eq!(
            report["skipped"],
            json!([
                {"target": self.drums, "track": self.drums, "reason": "kit"},
                {"target": self.kick_clip, "track": self.drums, "reason": "kit"},
            ])
        );
        let check = run(&format!("scale check {}", self.bass));
        let flagged: Vec<_> = check["tracks"][0]["off_scale"]
            .as_array()
            .expect("off-scale notes")
            .iter()
            .map(|note| text(note, "note"))
            .collect();
        let expected = [&self.passing, &self.accidental];
        assert_eq!(flagged, expected[..if matched { 1 } else { 2 }], "{check}");
    }
}

fn check_key(row: &Value, name: &str) {
    assert_eq!(row["name"], name, "{row}");
    assert!(
        row["confidence"].as_f64().expect("key confidence") >= MIN_KEY_CONFIDENCE,
        "{row}"
    );
}

fn check_pitch(hz: f64, midi: u8) {
    let expected = 440.0 * 2.0_f64.powf((f64::from(midi) - 69.0) / 12.0);
    let cents = 1200.0 * (hz / expected).log2();
    assert!(
        cents.abs() <= 50.0,
        "heard {hz:.2} Hz, expected {expected:.2} Hz ({cents:+.1} cents)"
    );
}

fn render(root: &Path, run: &impl Fn(&str) -> Value, file: &str) -> Vec<[f32; 2]> {
    let result = run(&format!(
        "render {file} --from 0 --to 40 --tail 0 --rate {RATE} --bits 32f"
    ));
    assert_eq!(result["clipped_samples"], 0, "{result}");
    let mut wav = WavReader::open(root.join("client").join(file)).expect("rendered WAV");
    assert_eq!(
        wav.spec(),
        WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        }
    );
    let mut samples = wav.samples::<f32>().map(|sample| {
        let value = sample.expect("read float sample");
        // The float encoder does not count out-of-range values as clipped.
        assert!(
            value.is_finite() && value.abs() < 1.0,
            "{file}: invalid sample {value}"
        );
        value
    });
    std::iter::from_fn(|| Some([samples.next()?, samples.next().expect("right channel")])).collect()
}

fn check_export(frames: &[[f32; 2]], loop_root: u8, kick_midi: u8) {
    // The bass ends at beat 16. The kick is alone at 20, and the loop's second pass starts at 32.
    let hit = &frames[20 * FRAMES_PER_BEAT..22 * FRAMES_PER_BEAT];
    let kick = estimate_fundamental(hit, RATE).expect("audible, pitched kick in the export");
    check_pitch(kick.hz, kick_midi);
    let repeated_loop = &frames[32 * FRAMES_PER_BEAT..40 * FRAMES_PER_BEAT];
    let reading = chroma(repeated_loop, RATE).expect("audible chord loop in the export");
    let key = estimate_key(&reading.bins).expect("exported loop has a key");
    assert_eq!((key.root, key.minor), (loop_root, true), "{key:?}");
    assert!(key.confidence >= MIN_KEY_CONFIDENCE, "{key:?}");
}

#[test]
fn corrects_one_bass_note_the_loop_and_the_kick_in_the_saved_song() {
    let temp = live::dirs();
    let root = temp.path();
    let source = root.join("server/loop.wav");
    tones::write_chords_wav(&source, tones::E_MINOR, 1.0, RATE, 15.0);
    kick::write_kick_wav(&root.join("server/kick.wav"));
    let source_bytes = fs::read(&source).unwrap();

    let mut server = live::Live::start(root);
    let live = |line: &str| call(root, "", line);
    let song = Song::build(&live);
    live("save");
    let project = root.join("server/Untitled.ffp");
    let saved = fs::read(&project).unwrap();
    let status = live("status");
    assert_eq!(status["dirty"], false);

    let bass = format!("note list {}", song.bass);
    let hit = format!("note list {}", song.drums);
    let kick_probe = format!("tune detect {} --pad C2", song.drums);
    let clips = format!("clip list {}", song.loop_track);
    let mut bass_notes = live(&bass);
    let mut loop_clips = live(&clips);
    assert_eq!(loop_clips["clips"][0]["file"], "loop.wav");
    let file_probe = "audio scale ../server/loop.wav";
    let file = live(file_probe);
    check_key(&file, "E minor");
    assert!(
        (file["tuning_cents"].as_i64().unwrap() - 15).abs() <= 5,
        "{file}"
    );
    let loop_probe = format!("scale detect {}", song.loop_clip);
    let bass_probe = format!("scale detect {}", song.bass);
    check_key(&live(&loop_probe), "E minor");
    check_key(&live(&bass_probe), "D minor");
    song.check_report(&live, false);
    let untuned = live(&kick_probe);
    check_pitch(untuned["hz"].as_f64().unwrap(), 40); // E2
    let before = render(root, &live, "before.wav");
    let after_queries = live("status");
    for field in ["dirty", "revision", "undo_depth", "redo_depth"] {
        assert_eq!(after_queries[field], status[field], "{field}");
    }
    assert_eq!(fs::read(&project).unwrap(), saved);

    let fixed = live(&format!("scale fix {} {}", song.bass, song.accidental));
    assert_eq!(
        fixed["fixed"],
        json!([{"note": song.accidental, "from": "D#2", "to": "D2"}])
    );
    let note = bass_notes["notes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|note| note["id"] == song.accidental)
        .unwrap();
    note["pitch"] = json!(38);
    let matched = live(&format!("scale match {}", song.loop_clip));
    let cents = matched["pitch_cents"].as_i64().unwrap();
    assert!((cents + 215).abs() <= 5, "{matched}");
    loop_clips["clips"][0]["pitch_cents"] = json!(cents);

    let tune = live(&format!("tune set {} --pad C2 --to root", song.drums));
    assert_eq!(tune["to_note"], "D2", "{tune}");
    let tuned = live(&kick_probe);
    check_pitch(tuned["hz"].as_f64().unwrap(), 38); // D2
    live("undo");
    assert_eq!(live(&kick_probe), untuned);
    assert_eq!(live(&bass), bass_notes);
    assert_eq!(live(&clips), loop_clips);
    live("redo");
    assert_eq!(live(&kick_probe), tuned);
    live("save");
    live("quit");
    assert!(server.0.wait().unwrap().success());

    let disk = |line: &str| call(root, "-p ../server/Untitled.ffp", line);
    song.check_report(&disk, true);
    assert_eq!(disk(file_probe), file);
    check_key(&disk(&loop_probe), "D minor");
    check_key(&disk(&bass_probe), "D minor");
    assert_eq!(disk(&kick_probe), tuned);
    assert_eq!(disk(&bass), bass_notes);
    assert_eq!(disk(&clips), loop_clips);
    assert_eq!(
        disk(&hit)["notes"],
        json!([{"id": song.hit, "pitch": 36, "start": 20.0, "length": 2.0, "vel": 100}])
    );
    let after = render(root, &disk, "after.wav");
    assert_eq!(fs::read(source).unwrap(), source_bytes);
    assert_eq!(before.len(), 40 * FRAMES_PER_BEAT);
    assert_eq!(before.len(), after.len());
    check_export(&before, 4, 40); // E minor and E2
    check_export(&after, 2, 38); // D minor and D2
}
