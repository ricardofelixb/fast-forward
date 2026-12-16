//! Tests cues with synthetic input and a frame-driven output, never real devices.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
mod fake;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use ff_engine::{Session, SessionHandle, audio::SimulatedOutput, input::InputFormat};
use serde_json::Value;

use fake::{FakeInput, command, select};

const RATE: u32 = 44_100;
const BLOCK: usize = 441;
const HOP: Duration = Duration::from_millis(10);

struct Rig {
    fake: FakeInput,
    session: SessionHandle,
    output: SimulatedOutput,
    time: Arc<Mutex<Instant>>,
    seed: u32,
}

impl Rig {
    fn new() -> Self {
        let time = Arc::new(Mutex::new(Instant::now()));
        let clock = Arc::clone(&time);
        let fake = FakeInput::new(InputFormat::F32);
        let (session, output) =
            Session::start_with_simulated_audio(None, fake.clone(), RATE, move || {
                *clock.lock().expect("test clock lock")
            })
            .expect("start isolated session");
        Self {
            fake,
            session,
            output,
            time,
            seed: 42,
        }
    }

    fn command(&self, name: &str, args: &[&str]) -> Value {
        command(&self.session, name, args)
    }

    fn cues(&self) -> Value {
        self.command("cue list", &[])
    }

    fn step(&mut self, blocks: usize, speech: bool) {
        let mut speaker = [0.0; BLOCK * 2];
        let mut mic = [0.0; BLOCK * 2];
        for _ in 0..blocks {
            self.output.process(&mut speaker);
            let end = {
                let mut time = self.time.lock().expect("test clock lock");
                *time += HOP;
                *time
            };
            for pair in mic.chunks_exact_mut(2) {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                let noise = f32::from((self.seed >> 16) as u16) / 32768.0 - 1.0;
                pair[0] = noise * if speech { 0.2 } else { 0.0001 };
            }
            self.fake.samples(0, |input| input.f32_at(&mic, end));
            // The owner runs its poll before answering; no sleeps or wall-clock races.
            drop(self.session.status());
        }
    }
}

#[test]
fn backs_up_to_the_heard_beat_and_exports_only_master() {
    let mut rig = Rig::new();
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("tempo set", &["120"]);
    rig.command("play", &[]);
    rig.step(451, false); // 4.51 s including the 10 ms output buffer delay.
    rig.step(25, true);
    rig.step(130, false);
    let list = rig.cues();
    let cues = list["cues"].as_array().unwrap();
    assert_eq!(cues.len(), 1, "{list}");
    let cue = &cues[0];
    assert_eq!(cue["id"], "q1");
    assert!(
        (cue["onset"]["beat"].as_f64().unwrap() - 9.0).abs() <= 0.05,
        "{cue}"
    );
    assert_eq!(cue["uncertainty_ms"], 30);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("master.wav");
    let history = rig.command(
        "listen",
        &["--cue", "latest", "--out", file.to_str().unwrap()],
    );
    assert_eq!(history["cue"]["onset"], cue["onset"]);
    let after = history["captured_s"].as_f64().unwrap()
        - history["cue"]["onset_in_wav_s"].as_f64().unwrap();
    assert!((after - 1.0).abs() < 1.0 / f64::from(RATE), "{history}");
    assert_eq!(history["requested_s"], 8.0);
    assert_eq!(history["measured"]["silent"], true);
    assert!(
        hound::WavReader::open(file)
            .unwrap()
            .samples::<i16>()
            .all(|s| s.unwrap() == 0)
    );
}
