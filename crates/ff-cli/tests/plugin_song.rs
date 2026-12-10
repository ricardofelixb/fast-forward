//! Verify an edited CLAP song through the real CLI and fresh sessions without audio devices.
#![forbid(unsafe_code)]

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use std::{
    fs,
    path::Path,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ff_clap::fixture_edit_gain;
use ff_core::Project;
use ff_engine::{Session, ipc::Server};
use no_input::NoInput;
use serde_json::Value;

fn cli(dir: &Path, args: &[&str]) -> Value {
    let output = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir)
        .env("CLAP_PATH", "")
        .args(args)
        .arg("--json")
        .output()
        .expect("run the CLI");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI returns JSON")
}

fn samples(dir: &Path, file: &str) -> Vec<f32> {
    hound::WavReader::open(dir.join(file))
        .expect("render produced a WAV")
        .samples()
        .collect::<Result<_, _>>()
        .expect("render produced 32-bit float samples")
}

fn serve(dir: &Path) -> JoinHandle<()> {
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).expect("bind fixture socket");
    let session = Session::start_with_input(None, false, NoInput).expect("simulated live audio");
    thread::spawn(move || server.run(&session).expect("serve fixture session"))
}

#[test]
fn edited_instrument_keeps_its_sound_after_save_and_reopen() {
    if !plugin::in_fixture("edited_instrument_keeps_its_sound_after_save_and_reopen") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let run = |args: &[&str]| cli(dir, args);
    let measure = [
        "measure", "--track", "t1", "--from", "0", "--to", "2", "--tail", "0",
    ];
    let render = |file| {
        [
            "render", file, "--from", "0", "--to", "2", "--tail", "0", "--bits", "32f",
        ]
    };
    let notes = ["note", "list", "t1"];
    let song = dir.join("song.ffp");

    let live = serve(dir);
    run(&["track", "add", "Keys"]);
    run(&["track", "plugin", "t1", "ff.fixture"]);
    run(&["note", "add", "t1", "C4", "0", "1", "--vel", "90"]);
    run(&["note", "add", "t1", "E4", "1", "1", "--vel", "60"]);
    let phrase = run(&notes);
    run(&["save", "song.ffp"]);
    let original = fs::read(&song).unwrap();
    assert_eq!(run(&["status"])["dirty"], false);
    run(&render("initial.wav"));
    let initial = run(&measure);

    // Instance 1 is live; render and measure each use a separate offline instance.
    fixture_edit_gain(1, 64, true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while run(&["status"])["dirty"] != true {
        assert!(
            Instant::now() < deadline,
            "the live fixture did not report its gain change"
        );
        thread::sleep(Duration::from_millis(10));
    }
    run(&render("edited.wav"));
    let initial_wav = samples(dir, "initial.wav");
    let edited_wav = samples(dir, "edited.wav");
    assert_ne!(edited_wav, initial_wav);
    assert_eq!(edited_wav.len(), initial_wav.len());
    assert!(
        edited_wav
            .iter()
            .zip(initial_wav)
            .all(|(&sample, initial)| { (sample - 0.5 * initial).abs() <= f32::EPSILON })
    );
    let edited = run(&measure);
    assert_eq!(edited["scope"], "t1");
    assert_eq!(edited["from"], 0.0);
    assert_eq!(edited["to"], 2.0);
    let db_change = edited["peak_dbfs"].as_f64().unwrap() - initial["peak_dbfs"].as_f64().unwrap();
    assert!(
        (db_change + 6.02).abs() < 0.01,
        "half gain measured {db_change} dB"
    );
    assert_eq!(fs::read(&song).unwrap(), original);
    assert_eq!(run(&["status"])["dirty"], true);
    run(&["save"]);
    let saved = Project::load(&song).unwrap();
    assert_eq!(
        saved.tracks()[0].clap_state().unwrap().as_ref(),
        [&[0, 255, 128, 64][..], &1.0_f64.to_le_bytes()].concat()
    );
    run(&["quit"]);
    live.join().unwrap();

    let fresh = serve(dir);
    run(&["open", "song.ffp"]);
    assert_eq!(run(&notes), phrase);
    assert_eq!(run(&measure), edited);
    run(&render("fresh.wav"));
    assert_eq!(samples(dir, "fresh.wav"), edited_wav);
    run(&["quit"]);
    fresh.join().unwrap();

    let disk = |args: &[&str]| run(&[&["-p", "song.ffp"][..], args].concat());
    assert_eq!(disk(&measure), edited);
    disk(&render("reopened.wav"));
    assert_eq!(samples(dir, "reopened.wav"), edited_wav);
}
