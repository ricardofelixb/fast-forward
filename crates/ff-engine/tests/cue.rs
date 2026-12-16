//! Tests cues with synthetic input and a frame-driven output, never real devices.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
#[expect(
    dead_code,
    reason = "other test binaries use the fixture's wall-clock session constructors"
)]
mod fake;

use std::{
    collections::VecDeque,
    env, fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use ff_core::Command;
use ff_engine::{
    RequestError, Session, SessionHandle,
    audio::SimulatedOutput,
    input::{InputFailure, InputFormat},
};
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
    delay: VecDeque<[f32; BLOCK * 2]>,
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
            delay: VecDeque::from([[0.0; BLOCK * 2]; 3]),
        }
    }

    fn command(&self, name: &str, args: &[&str]) -> Value {
        command(&self.session, name, args)
    }

    fn cues(&self) -> Value {
        self.command("cue list", &[])
    }

    fn error(&self, name: &str, args: &[&str]) -> RequestError {
        self.session
            .execute(
                Command::parse_text(name, args)
                    .expect("valid command syntax")
                    .into(),
            )
            .result
            .expect_err("command should fail")
    }

    fn advance(&self, duration: Duration) {
        *self.time.lock().expect("test clock lock") += duration;
    }

    fn step(&mut self, blocks: usize, speech: bool) {
        self.feed(blocks, if speech { 0.2 } else { 0.0 }, 0.0, 0);
    }

    fn feed(&mut self, blocks: usize, speech: f32, bleed: f32, skip: usize) {
        self.feed_signal(blocks, bleed, |block, i, noise| {
            let volume = if block == 0 && i < skip { 0.0 } else { speech };
            noise * (0.0001 + volume)
        });
    }

    fn feed_signal(
        &mut self,
        blocks: usize,
        bleed: f32,
        signal: impl Fn(usize, usize, f32) -> f32,
    ) {
        let mut speaker = [0.0; BLOCK * 2];
        let mut mic = [0.0; BLOCK * 2];
        for block in 0..blocks {
            self.output.process(&mut speaker);
            let delayed = self
                .delay
                .pop_front()
                .expect("three blocks of fake acoustic delay");
            self.delay.push_back(speaker);
            let end = {
                let mut time = self.time.lock().expect("test clock lock");
                *time += HOP;
                *time
            };
            for (i, pair) in mic.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                let noise = f32::from((self.seed >> 16) as u16) / 32768.0 - 1.0;
                pair[0] = signal(block, i, noise) + delayed[2 * i] * bleed;
            }
            self.fake.samples(0, |input| input.f32_at(&mic, end));
            // The owner runs its poll before answering; no sleeps or wall-clock races.
            drop(self.session.status());
        }
    }
}

#[test]
fn detector_gain_requires_opt_in_and_leaves_cue_levels_and_master_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = Rig::new();
    select(&rig.session);
    assert_eq!(
        rig.command("cue enable", &["--gain-db", "20"])["detector"]["gain_db"],
        20.0
    );
    assert_eq!(rig.command("cue enable", &[])["detector"]["gain_db"], 20.0);
    rig.command("play", &[]);
    rig.step(451, false);
    rig.feed(35, 0.003, 0.0, 0);
    rig.step(106, false);
    let cues = rig.cues();
    assert_eq!(cues["cues"].as_array().unwrap().len(), 1, "{cues}");
    assert!(
        cues["cues"][0]["level_dbfs"].as_f64().unwrap() < -55.0,
        "{cues}"
    );
    let path = dir.path().join("quiet.wav");
    let reply = listen(&rig, &path, "latest", "2");
    assert!((reply["cue"]["onset"]["beat"].as_f64().unwrap() - 9.0).abs() <= 0.05);
    assert!(
        hound::WavReader::open(path)
            .unwrap()
            .samples::<i16>()
            .all(|sample| sample.unwrap() == 0)
    );
    rig.command("cue disable", &[]);
    assert_eq!(rig.command("cue enable", &[])["detector"]["gain_db"], 0.0);
    rig.step(20, false);
    rig.feed(35, 0.003, 0.0, 0);
    let cues = rig.cues();
    assert!(cues["cues"].as_array().unwrap().is_empty(), "{cues}");
    assert_eq!(cues["rejected"]["quiet"], 1);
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
    assert!((1.54..=1.56).contains(&cue["ago_s"].as_f64().unwrap()));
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

fn listen(rig: &Rig, file: &Path, id: &str, seconds: &str) -> Value {
    rig.command(
        "listen",
        &[
            "--cue",
            id,
            "--last",
            seconds,
            "--out",
            file.to_str().expect("UTF-8 test path"),
        ],
    )
}

#[test]
fn loop_seek_stopped_and_count_in_follow_the_heard_timeline() {
    let mut rig = Rig::new();
    let dir = tempfile::tempdir().unwrap();
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("track add", &["notes"]);
    rig.command("loop set", &["4", "8"]);
    rig.command("loop on", &[]);
    rig.command("tempo set", &["120"]);
    rig.command("seek", &["7.8"]);
    rig.command("play", &[]);
    rig.step(16, false);
    rig.step(25, true);
    rig.step(150, false);
    let first = listen(&rig, &dir.path().join("loop.wav"), "latest", "8");
    assert!(
        (first["cue"]["onset"]["beat"].as_f64().unwrap() - 4.1).abs() < 0.03,
        "{first}"
    );
    assert!(
        first["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|span| span["cause"] == "loop")
    );

    rig.command("loop off", &[]);
    rig.command("seek", &["3.5"]);
    rig.step(25, false);
    rig.feed(25, 0.2, 0.0, BLOCK - 2);
    rig.step(150, false);
    let after_seek = rig.cues();
    let cue = &after_seek["cues"][1];
    assert_eq!(
        cue["onset"],
        serde_json::json!({"beat":4.0,"bar":2,"beat_in_bar":1.0}),
        "{after_seek}"
    );
    let full = listen(&rig, &dir.path().join("seek.wav"), "latest", "8");
    assert!(
        full["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|span| span["cause"] == "seek")
    );
    let file = dir.path().join("fractional.wav");
    let short = listen(&rig, &file, "latest", "0.123456");
    assert_eq!(short["partial"], false, "{short}");
    let frames = hound::WavReader::open(file).unwrap().duration();
    assert_eq!(frames, 5444);
    let spans = short["segments"].as_array().unwrap();
    let seconds: f64 = spans
        .iter()
        .map(|span| span["duration_s"].as_f64().unwrap())
        .sum();
    assert!((seconds * f64::from(RATE) - f64::from(frames)).abs() < 1e-8);
    rig.command("stop", &[]);
    rig.step(10, false);
    rig.step(25, true);
    rig.step(145, false);
    let stopped = listen(&rig, &dir.path().join("stopped.wav"), "latest", "8");
    let list = rig.cues();
    assert_eq!(list["cues"][2]["transport"], "stopped", "{list}");
    let span = stopped["segments"].as_array().unwrap().last().unwrap();
    let stop_end = span["to"]["beat"].as_f64().unwrap();
    assert!((stopped["cue"]["onset"]["beat"].as_f64().unwrap() - stop_end).abs() <= 0.001);
    assert!(
        (stopped["captured_s"].as_f64().unwrap()
            - stopped["cue"]["onset_in_wav_s"].as_f64().unwrap()
            - 1.0 / f64::from(RATE))
        .abs()
            < 1e-8
    );

    rig.command("count-in on", &[]);
    rig.command("record", &[]);
    rig.step(10, false);
    rig.step(25, true);
    let list = rig.cues();
    assert_eq!(list["cues"][3]["transport"], "count_in", "{list}");
    let count_in = listen(&rig, &dir.path().join("count.wav"), "latest", "8");
    assert_eq!(count_in["segments"], stopped["segments"]);
}

#[test]
fn retention_caps_cues_and_expires_by_age_history_and_open() {
    let mut rig = Rig::new();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("replacement.ffp");
    rig.command("save", &[project.to_str().unwrap()]);
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("play", &[]);
    rig.step(10, false);
    for _ in 0..17 {
        rig.step(24, true);
        rig.step(133, false);
    }
    let list = rig.cues();
    let cues = list["cues"].as_array().unwrap();
    assert_eq!(cues.len(), 16, "{list}");
    assert_eq!(cues[0]["id"], "q2");
    assert_eq!(cues[15]["id"], "q17");
    assert_eq!(rig.error("listen", &["--cue", "q1"]).code, "cue_expired");
    rig.advance(Duration::from_secs(21));
    assert_eq!(
        rig.error("listen", &["--cue", "latest"]).code,
        "cue_none_recent"
    );
    assert_eq!(
        listen(&rig, &dir.path().join("older.wav"), "q17", "2")["cue"]["id"],
        "q17"
    );
    rig.advance(Duration::from_secs(100));
    assert_eq!(rig.error("listen", &["--cue", "q17"]).code, "cue_expired");
    rig.step(5, false);
    rig.step(25, true);
    assert_eq!(rig.cues()["cues"][0]["id"], "q18");
    rig.step(3100, false);
    assert_eq!(rig.error("listen", &["--cue", "q18"]).code, "cue_expired");
    rig.step(25, true);
    assert_eq!(rig.cues()["cues"][0]["id"], "q19");
    rig.command("open", &[project.to_str().unwrap()]);
    assert_eq!(rig.cues()["cues"], serde_json::json!([]));
    assert_eq!(rig.error("listen", &["--cue", "q19"]).code, "cue_expired");
}

#[test]
fn opt_in_shares_only_the_reader_and_leaves_midi_armed() {
    let mut rig = Rig::new();
    assert!(rig.fake.is_empty());
    assert_eq!(rig.error("cue enable", &[]).code, "cue_no_input");
    assert!(rig.session.status().input.selected.is_none());
    assert_eq!(rig.fake.open_count(), 0);
    select(&rig.session);
    assert_eq!(
        rig.error("cue enable", &["--channel", "3"]).code,
        "cue_channel_unavailable"
    );
    rig.command("track add", &["voice"]);
    rig.command("track input", &["t1", "2"]);
    rig.command("hum enable", &[]);
    let error = rig.error("cue enable", &[]);
    assert_eq!(error.code, "input_busy");
    assert_eq!(error.hint, "Run fast-forward hum disable first.");
    rig.command("hum disable", &[]);
    assert_eq!(rig.command("cue enable", &[])["input"]["device"], "Stereo");
    assert_eq!(
        rig.command("cue enable", &["--channel", "2"])["input"]["channel"],
        1
    );
    let error = rig.error("hum enable", &[]);
    assert_eq!(error.code, "input_busy");
    assert_eq!(error.hint, "Run fast-forward cue disable first.");
    rig.command("count-in off", &[]);
    rig.command("record", &[]);
    let mut midi = rig.session.midi_router().unwrap();
    midi.handle(&[0x90, 60, 96]);
    rig.step(25, false);
    rig.step(25, true);
    midi.handle(&[0x80, 60, 0]);
    rig.step(6, false);
    rig.command("stop", &[]);
    rig.step(5, false);
    assert_eq!(rig.session.snapshot().tracks()[0].notes().len(), 1);
    assert_eq!(rig.cues()["cues"][0]["id"], "q1");
    rig.fake.report(0, InputFailure::Disconnected);
    assert_eq!(rig.cues()["input"]["state"], "lost");
    assert_eq!(rig.cues()["cues"][0]["id"], "q1");
    select(&rig.session);
    assert_eq!(rig.cues()["input"]["state"], "off");
    rig.command("cue enable", &[]);
    rig.command("input off", &[]);
    assert_eq!(rig.cues()["input"]["state"], "off");
    assert_eq!(rig.cues()["cues"][0]["id"], "q1");
    rig.command("cue disable", &[]);
    assert_eq!(rig.cues()["cues"], serde_json::json!([]));
    assert_eq!(rig.error("listen", &["--cue", "q1"]).code, "cue_disabled");
}

#[test]
fn aligned_but_independent_input_is_not_playback_bleed() {
    let mut rig = Rig::new();
    rig.command("track add", &["Trial"]);
    rig.command("tempo set", &["120"]);
    for i in 0..10 {
        let beat = (2 + i * 4).to_string();
        rig.command("note add", &["t1", "G3", &beat, "0.5"]);
    }
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("play", &[]);
    rig.step(101, false);
    for i in 0..10 {
        rig.feed_signal(35, 0.0, |block, frame, noise| {
            let phase = (block * BLOCK + frame) as f32 / RATE as f32;
            noise * 0.0001 + (std::f32::consts::TAU * 760.0 * phase).sin() * 0.2
        });
        let list = rig.cues();
        let cues = list["cues"].as_array().unwrap();
        assert_eq!(cues.len(), i + 1, "{list}");
        let beat = cues[i]["onset"]["beat"].as_f64().unwrap();
        assert!((beat - (2 + i * 4) as f64).abs() < 0.05, "{list}");
        assert_eq!(list["rejected"]["bleed"], 0, "{list}");
        rig.step(165, false);
    }
}

#[test]
fn two_minutes_of_delayed_trial_playback_do_not_create_cues() {
    let mut rig = Rig::new();
    rig.command("track add", &["Trial"]);
    rig.command("tempo set", &["120"]);
    for bar in 0..8 {
        for (pitch, offset) in [("C4", 0), ("G3", 2), ("E3", 3)] {
            let beat = (bar * 4 + offset).to_string();
            rig.command("note add", &["t1", pitch, &beat, "0.5"]);
        }
    }
    rig.command("loop set", &["0", "32"]);
    rig.command("loop on", &[]);
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("play", &[]);
    let bleed = 10.0_f32.powf(-10.0 / 20.0);
    for _ in 0..60 {
        rig.feed(200, 0.0, bleed, 0);
        assert_eq!(rig.cues()["cues"], serde_json::json!([]), "{}", rig.cues());
    }
    assert!(rig.cues()["rejected"]["bleed"].as_u64().unwrap() >= 60);
}

#[test]
fn rejects_a_quiet_playback_copy_when_detector_gain_makes_it_eligible() {
    let mut rig = Rig::new();
    rig.command("track add", &["Trial"]);
    rig.command("note add", &["t1", "G3", "1", "0.75"]);
    select(&rig.session);
    rig.command("cue enable", &["--gain-db", "20"]);
    rig.command("play", &[]);
    rig.feed(120, 0.0, 10.0_f32.powf(-40.0 / 20.0), 0);
    let status = rig.cues();
    assert_eq!(status["cues"], serde_json::json!([]), "{status}");
    assert!(
        status["rejected"]["bleed"].as_u64().unwrap() > 0,
        "{status}"
    );
}

#[test]
fn rejects_delayed_master_but_accepts_speech_over_it() {
    let mut rig = Rig::new();
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.ffp");
    let file = dir.path().join("speaker.wav");
    rig.command("save", &[song.to_str().unwrap()]);
    let mut wav = hound::WavWriter::create(
        &file,
        hound::WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for i in 0..RATE * 7 {
        let time = i as f32 / RATE as f32;
        let sample = if [(0.5..0.9), (3.0..3.4), (5.0..5.8)]
            .iter()
            .any(|rise| rise.contains(&time))
        {
            (std::f32::consts::TAU * 2000.0 * time).sin() * 0.05
        } else {
            0.0
        };
        wav.write_sample(sample).unwrap();
        wav.write_sample(sample).unwrap();
    }
    wav.finalize().unwrap();
    rig.command("audio import", &[file.to_str().unwrap()]);
    select(&rig.session);
    rig.command("cue enable", &[]);
    rig.command("play", &[]);
    let bleed = 10.0_f32.powf(-10.0 / 20.0);
    rig.feed(303, 0.0, bleed, 0);
    assert_eq!(rig.cues()["cues"], serde_json::json!([]));
    assert!(
        rig.cues()["rejected"]["bleed"].as_u64().unwrap() > 0,
        "{}",
        rig.cues()
    );
    rig.feed(40, 0.7, bleed, 0);
    rig.feed(30, 0.0, bleed, 0);
    let list = rig.cues();
    assert_eq!(list["cues"].as_array().unwrap().len(), 1, "{list}");
    // With headphones, a master rise 100 ms before the mic onset is outside the guard.
    rig.step(138, false);
    rig.feed(25, 0.05, 0.0, 0);
    let list = rig.cues();
    assert_eq!(list["cues"].as_array().unwrap().len(), 2, "{list}");
}

#[test]
fn cues_leave_home_cache_and_project_untouched() {
    const ROOT: &str = "FF_CUE_PRIVACY_ROOT";
    if let Some(root) = env::var_os(ROOT) {
        let root = Path::new(&root);
        let mut rig = Rig::new();
        let file = root.join("project/song.ffp");
        rig.command("save", &[file.to_str().unwrap()]);
        let before = fs::read(&file).unwrap();
        select(&rig.session);
        rig.command("cue enable", &[]);
        rig.command("play", &[]);
        rig.step(10, false);
        rig.step(24, true);
        assert_eq!(rig.cues()["cues"][0]["id"], "q1");
        rig.command("cue disable", &[]);
        assert_eq!(fs::read(file).unwrap(), before);
        assert_eq!(fs::read_dir(root.join("project")).unwrap().count(), 1);
        for dir in ["home", "cache", "config", "data", "tmp"] {
            assert_eq!(
                fs::read_dir(root.join(dir)).unwrap().count(),
                0,
                "wrote to {dir}"
            );
        }
    } else {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["project", "home", "cache", "config", "data", "tmp"] {
            fs::create_dir(dir.path().join(sub)).unwrap();
        }
        let output = std::process::Command::new(env::current_exe().unwrap())
            .args(["--exact", "cues_leave_home_cache_and_project_untouched"])
            .env(ROOT, dir.path())
            .env("HOME", dir.path().join("home"))
            .env("XDG_CACHE_HOME", dir.path().join("cache"))
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .env("TMPDIR", dir.path().join("tmp"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
