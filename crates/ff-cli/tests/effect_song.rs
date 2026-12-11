//! Run the installed CLAP effect workflow on one fixture song without audio devices.
#![forbid(unsafe_code)]

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use std::{
    path::Path,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ff_engine::{Session, ipc::Server};
use no_input::NoInput;
use serde_json::Value;

fn cli(dir: &Path, flags: &[&str], args: &[&str]) -> Value {
    let output = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir)
        .env("CLAP_PATH", "")
        .args(flags)
        .args(args)
        .arg("--json")
        .output()
        .expect("run fast-forward");
    assert!(
        output.status.success(),
        "{flags:?} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI returns JSON")
}

fn serve(dir: &Path) -> JoinHandle<()> {
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).expect("bind fixture socket");
    let session = Session::start_with_input(None, false, NoInput).expect("simulated live audio");
    thread::spawn(move || server.run(&session).expect("serve fixture session"))
}

fn render(dir: &Path, flags: &[&str], file: &str) -> Vec<u32> {
    cli(dir, flags, &["render", file, "--bits", "32f"]);
    hound::WavReader::open(dir.join(file))
        .expect("render produced a WAV")
        .samples::<f32>()
        .map(|sample| sample.expect("read float WAV sample").to_bits())
        .collect()
}

fn check_effect_audio(live: &impl Fn(&[&str]) -> Value, insert: &str) {
    let track = ["measure", "--track", "t1"];
    let rms = || live(&track)["rms_dbfs"].as_f64().expect("audible track");
    let active = rms();
    assert!(live(&["measure", "--return", "r1"])["rms_dbfs"].is_number());
    // Range renders pre-roll from beat zero: this window contains the earlier note's echoes.
    let late = live(&[
        "measure", "--return", "r1", "--from", "1", "--to", "2", "--tail", "0",
    ]);
    assert!(
        late["rms_dbfs"].is_number(),
        "no return signal after beat 1: {late}"
    );
    live(&["track", "insert", "bypass", "t1", insert, "on"]);
    let bypassed = rms();
    assert!(
        (active - bypassed).abs() > 0.1,
        "insert {active} dBFS, bypassed {bypassed} dBFS"
    );
    live(&["undo"]);
}

fn edit_return_feedback(live: &impl Fn(&[&str]) -> Value, insert: &str, effect: &str) {
    // The fixture sends its editor event to the next echo processor, with no instance selector.
    live(&["track", "insert", "remove", "t1", insert]);
    live(&["save", "song.ffp"]);
    assert_eq!(live(&["status"])["dirty"], false);
    ff_clap::fixture_edit_feedback(0.4);
    let deadline = Instant::now() + Duration::from_secs(2);
    while live(&["status"])["dirty"] != true {
        assert!(
            Instant::now() < deadline,
            "return edit did not mark the song dirty"
        );
        thread::sleep(Duration::from_millis(10));
    }
    live(&["undo"]); // Restore the insert and its lane, without reverting the editor tweak.
    assert_eq!(
        live(&["plugin", "param", "get", effect, "Feedback"])["param"]["value"],
        0.4
    );
}

#[test]
fn clap_effect_song_saves_its_sound_and_can_undo_a_preset() {
    if !plugin::in_fixture("clap_effect_song_saves_its_sound_and_can_undo_a_preset") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let live = |args: &[&str]| cli(dir, &[], args);
    let wav = |file| render(dir, &[], file);
    let running = serve(dir);
    live(&["track", "add", "Keys"]);
    live(&["note", "add", "t1", "C4", "0", "0.25", "--vel", "100"]);
    let dry_samples = wav("dry.wav").len();
    let added = live(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect",
    ]);
    let insert = added["insert"].as_str().unwrap();
    live(&["return", "add", "Echo"]);
    let added = live(&[
        "return",
        "effect",
        "add",
        "r1",
        "clap",
        "--plugin",
        "ff.effect",
    ]);
    let effect = added["effect"].as_str().unwrap();
    live(&["send", "set", "t1", "r1", "-6"]);
    for id in [insert, effect] {
        let info = live(&["plugin", "info", id]);
        assert_eq!(info["buffer_frames"], 64);
        assert_eq!(info["latency_frames"], 0);
    }
    let set = live(&["plugin", "param", "set", insert, "Feedback", "0.8"]);
    assert_eq!(set["param"]["value"], 0.8);
    let load = ["plugin", "preset", "load", effect, "Long"];
    assert_eq!(live(&load)["preset"]["name"], "Long");
    let mix = format!("{insert}.param:mix");
    live(&["automation", "set", "t1", &mix, "0", "0"]);
    live(&["automation", "set", "t1", &mix, "4", "1"]);

    let wet = wav("wet.wav");
    assert!(
        wet.len() > dry_samples,
        "the render should outlast the dry note and release"
    );
    check_effect_audio(&live, insert);

    edit_return_feedback(&live, insert, effect);
    live(&["save"]);
    let list = ["track", "insert", "list", "t1"];
    let inserts = live(&list);
    let mixer = live(&["mixer"]);
    let saved = wav("saved.wav");
    assert!(
        saved != wet,
        "the return editor edit should change the sound"
    );
    live(&["quit"]);
    running.join().unwrap();

    let fresh = serve(dir);
    live(&["open", "song.ffp"]);
    assert_eq!(live(&list), inserts);
    assert_eq!(live(&["mixer"]), mixer);
    assert!(
        wav("reopened.wav") == saved,
        "the reopened session sounds different"
    );

    // Reopening starts a new undo history. Load Long over the saved editor tweak.
    live(&load);
    let preset = wav("preset.wav");
    assert!(
        preset == wet,
        "reloading Long did not restore the original echoes"
    );
    live(&["undo"]);
    assert!(
        wav("undone.wav") == saved,
        "undo did not restore the saved echoes"
    );
    live(&["redo"]);
    assert!(
        wav("redone.wav") == preset,
        "redo did not restore the preset echoes"
    );
    live(&["quit", "--force"]);
    fresh.join().unwrap();

    let disk = render(dir, &["-p", "song.ffp"], "disk.wav");
    assert!(disk == saved, "disk and reopened session samples differ");
}
