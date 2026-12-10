//! Saved CLAP inserts through the WAV and measurement queries used by clients.
#![forbid(unsafe_code)]

#[path = "support/plugin.rs"]
mod plugin;

use std::{fs, path::Path};

use ff_core::{Command, CommandError, Project};
use ff_engine::{media, query};
use serde_json::{Value, json};
use tempfile::tempdir;

const RATE: u32 = 48_000;
const BLOCK: usize = ff_clap::BLOCK_FRAMES;

fn song() -> Value {
    serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).expect("fixture JSON")
}

fn add_insert<'a>(song: &'a mut Value, id: &str) -> &'a mut Value {
    song["next_id"]["insert"] = json!(2);
    song["tracks"][0]["inserts"] =
        json!([{"id":"i1", "kind":"clap", "clap_id":id, "bypassed":false}]);
    &mut song["tracks"][0]["inserts"][0]
}

fn load(dir: &Path, song: &Value) -> Project {
    let path = dir.join("song.ffp");
    fs::write(&path, song.to_string()).expect("write test project");
    Project::load(&path).expect("valid fixture project")
}

fn execute(project: &Project, name: &str, args: &[&str]) -> anyhow::Result<Value> {
    let cmd = Command::parse_text(name, args).expect("valid test command");
    query::execute(project, None, 0, &cmd)
}

fn wav(dir: &Path, project: &Project, extra: &[&str]) -> ff_dsp::Pcm {
    let path = dir.join("render.wav");
    let mut args = vec![
        path.to_str().expect("UTF-8 temporary path"),
        "--bits",
        "32f",
    ];
    args.extend_from_slice(extra);
    execute(project, "render", &args).expect("render WAV");
    media::decode(&path).expect("read rendered WAV")
}

fn first_sound(frames: &[[f32; 2]]) -> Option<usize> {
    frames.iter().position(|frame| frame[0] != 0.0)
}

#[test]
fn clap_insert_adds_one_block_plus_plugin_latency_and_bypass_is_dry() {
    if !plugin::in_fixture("clap_insert_adds_one_block_plus_plugin_latency_and_bypass_is_dry") {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    let tail = ["--tail", "0.2"];
    let dry = wav(dir, &load(dir, &song), &tail);
    assert_eq!(dry.rate, RATE);
    let onset = first_sound(&dry.frames).unwrap();
    for (id, delay) in [("ff.effect", BLOCK), ("ff.effect.latency", BLOCK + 32)] {
        add_insert(&mut song, id);
        let wet = wav(dir, &load(dir, &song), &tail);
        assert_eq!(first_sound(&wet.frames), Some(onset + delay), "{id}");
        assert_eq!(
            wet.frames[onset + delay],
            dry.frames[onset].map(|x| x * 0.5)
        );
    }
    add_insert(&mut song, "ff.effect")["bypassed"] = json!(true);
    let bypassed = wav(dir, &load(dir, &song), &tail);
    assert_eq!(bypassed.frames, dry.frames);
}

#[test]
fn missing_or_refused_effect_names_its_track_insert_and_descriptor() {
    if !plugin::in_fixture("missing_or_refused_effect_names_its_track_insert_and_descriptor") {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    let destination = dir.join("keep.wav");
    fs::write(&destination, b"keep me").unwrap();
    for id in ["ff.effect.missing", "ff.effect.mono"] {
        add_insert(&mut song, id);
        let project = load(dir, &song);
        for (name, args) in [
            ("render", &[destination.to_str().unwrap()][..]),
            ("measure", &["--track", "t1"][..]),
        ] {
            let failure = execute(&project, name, args).unwrap_err();
            let error = failure.downcast_ref::<CommandError>().unwrap();
            assert_eq!(error.code(), "clap_unavailable");
            for part in ["t1", "i1", id] {
                assert!(error.message().contains(part), "{error}");
            }
        }
        assert_eq!(fs::read(&destination).unwrap(), b"keep me");
    }
}
