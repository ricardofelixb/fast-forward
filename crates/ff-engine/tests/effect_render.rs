//! Saved CLAP effects through the WAV and measurement queries used by clients.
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
const QUIET: f32 = 0.000_031_622_777; // -90 dBFS
// Saved state: feedback 0.5 and mix 1.0, as two little-endian f64s.
const WET_ECHO: &str = "AAAAAAAA4D8AAAAAAADwPw==";

fn song() -> Value {
    serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).expect("fixture JSON")
}

fn add_insert<'a>(song: &'a mut Value, id: &str) -> &'a mut Value {
    song["next_id"]["insert"] = json!(2);
    song["tracks"][0]["inserts"] =
        json!([{"id":"i1", "kind":"clap", "clap_id":id, "bypassed":false}]);
    &mut song["tracks"][0]["inserts"][0]
}

fn send_to_effect(song: &mut Value, id: &str) {
    song["next_id"]["insert"] = json!(2);
    song["next_id"]["return"] = json!(2);
    song["tracks"][0]["sends"] = json!([{"return":"r1", "level_db":0}]);
    song["returns"] = json!([{
        "id":"r1", "name":"Echo", "volume_db":0, "pan":0, "muted":false,
        "effects":[{"id":"i1", "kind":"clap", "clap_id":id, "state":WET_ECHO}]
    }]);
}

fn load(dir: &Path, song: &Value) -> Project {
    let path = dir.join("song.ffp");
    fs::write(&path, song.to_string()).expect("write test project");
    Project::load(&path).expect("valid fixture project")
}

fn execute(project: &Project, name: &str, args: &[&str]) -> anyhow::Result<Value> {
    let cmd = Command::parse_text(name, args)?;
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

fn last_audible(pcm: &ff_dsp::Pcm) -> usize {
    pcm.frames
        .iter()
        .rposition(|frame| frame.iter().any(|sample| sample.abs() >= QUIET))
        .expect("fixture produces audible output")
}

#[test]
fn automatic_tail_retains_echoes_and_track_measure_agrees_with_wav() {
    if !plugin::in_fixture("automatic_tail_retains_echoes_and_track_measure_agrees_with_wav") {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    let dry = wav(dir, &load(dir, &song), &[]);
    add_insert(&mut song, "ff.effect")["state"] = json!(WET_ECHO);
    let project = load(dir, &song);
    let wet = wav(dir, &project, &[]);
    let echo_period = RATE as usize / 10;
    let delay = echo_period + BLOCK;
    assert_eq!(
        first_sound(&wet.frames),
        Some(first_sound(&dry.frames).unwrap() + delay)
    );
    for (offset, &sample) in dry.frames[..echo_period].iter().enumerate() {
        assert_eq!(wet.frames[delay + offset], sample, "first echo at {offset}");
        assert_eq!(
            wet.frames[delay + echo_period + offset],
            sample.map(|x| x * 0.5),
            "second echo at {offset}"
        );
    }
    let last = last_audible(&wet);
    assert!(
        last > RATE as usize,
        "retained more than 1 s of audible echoes"
    );
    assert!(wet.frames.len() > last + RATE as usize / 10);
    // The fixture declares a finite tail of 128 echo periods.
    assert!(wet.frames.len() >= 128 * echo_period);
    assert!(wet.frames.len() <= dry.frames.len() + 30 * RATE as usize);

    let samples = wet.frames.as_flattened();
    let measured: query::MeasureReport =
        serde_json::from_value(execute(&project, "measure", &["--track", "t1"]).unwrap()).unwrap();
    assert_eq!(measured.scope, "t1");
    assert_eq!(measured.measurement, ff_dsp::measure(samples, wet.rate));

    let fixed = wav(dir, &project, &["--tail", "1"]);
    let no_tail = wav(dir, &project, &["--tail", "0"]);
    assert_eq!(fixed.frames.len() - no_tail.frames.len(), RATE as usize);
    assert_eq!(*fixed.frames, wet.frames[..fixed.frames.len()]);
}

#[test]
fn clap_return_delays_the_send_in_chain_order_and_bypass_passes_it_through() {
    if !plugin::in_fixture(
        "clap_return_delays_the_send_in_chain_order_and_bypass_passes_it_through",
    ) {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    song["tracks"][0]["volume_db"] = json!(-12); // Leave headroom for the dry plus bypassed send.
    let tail = ["--tail", "0.25"];
    let dry = wav(dir, &load(dir, &song), &tail);
    let period = RATE as usize / 10;
    let delay = period + BLOCK + 32;
    send_to_effect(&mut song, "ff.effect.latency");
    let wet = wav(dir, &load(dir, &song), &tail);
    assert!(
        wet.frames[..delay] == dry.frames[..delay],
        "dry before the first echo"
    );
    assert!(
        wet.frames[delay..delay + period] == dry.frames[..period],
        "first echo matches the send"
    );

    song["returns"][0]["effects"][0]["bypassed"] = json!(true);
    let bypassed = wav(dir, &load(dir, &song), &tail);
    for (&bypassed, &dry) in bypassed.frames.iter().zip(&dry.frames) {
        assert_eq!(bypassed, dry.map(|sample| 2.0 * sample));
    }

    // The reverb clips a hot send but not its half-level second echo, so the
    // stages don't commute. Compare the second echo with a reverb-only reference.
    song["tracks"][0]["volume_db"] = json!(6);
    let mut echo = song["returns"][0]["effects"][0].clone();
    echo["bypassed"] = json!(false);
    let reverb = json!({"id":"reverb1", "kind":"reverb", "params":{"mix":1.0}});
    song["returns"][0]["effects"] = json!([reverb]);
    let room = wav(dir, &load(dir, &song), &tail);
    song["returns"][0]["effects"] = json!([reverb, echo]);
    let chain = wav(dir, &load(dir, &song), &tail);
    song["returns"][0]["effects"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    let reversed = wav(dir, &load(dir, &song), &tail);
    let reflections = period / 8..period / 2; // After the dry pulse, before the third echo.
    let mut differs = false;
    for offset in reflections {
        let i = delay + period + offset;
        for ch in 0..2 {
            let expected = room.frames[period + offset][ch] + 0.5 * room.frames[offset][ch];
            assert!((chain.frames[i][ch] - expected).abs() < 1e-7, "frame {i}");
            differs |= (reversed.frames[i][ch] - expected).abs() > 1e-5;
        }
    }
    assert!(differs, "reverb after the echo sounds different");
}

#[test]
fn automatic_tail_keeps_return_echoes_after_the_dry_track_ends() {
    if !plugin::in_fixture("automatic_tail_keeps_return_echoes_after_the_dry_track_ends") {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    let dry = wav(dir, &load(dir, &song), &[]);
    send_to_effect(&mut song, "ff.effect");
    let project = load(dir, &song);
    let wet = wav(dir, &project, &[]);
    let period = RATE as usize / 10;
    for (index, gain) in [(1, 1.0), (2, 0.5)] {
        let start = index * period + BLOCK;
        assert!(start > last_audible(&dry));
        for (offset, &frame) in dry.frames[..period].iter().enumerate() {
            assert_eq!(wet.frames[start + offset], frame.map(|x| x * gain));
        }
    }
    let last = last_audible(&wet);
    assert!(
        last > RATE as usize,
        "the return has more than 1 s of audible echoes"
    );
    assert!(
        wet.frames.len() > last + period,
        "ends after the echoes decay"
    );
    assert!(
        wet.frames.len() >= 128 * period,
        "honors the plugin's declared tail"
    );
    assert!(wet.frames.len() <= dry.frames.len() + 30 * RATE as usize);
}

#[test]
fn unplayable_return_effects_fail_only_when_the_render_includes_their_sends() {
    if !plugin::in_fixture(
        "unplayable_return_effects_fail_only_when_the_render_includes_their_sends",
    ) {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let destination = dir.join("keep.wav");
    fs::write(&destination, b"keep me").unwrap();
    let render = [destination.to_str().unwrap()];
    let mut song = song();
    song["tracks"][0]["clips"] = json!([]); // No signal, but the send is routed.
    for id in ["ff.effect.missing", "ff.effect.mono"] {
        send_to_effect(&mut song, id);
        let project = load(dir, &song);
        for (name, args) in [
            ("render", &render[..]),
            ("measure", &["--return", "r1"][..]),
        ] {
            let failure = execute(&project, name, args).unwrap_err();
            let error = failure.downcast_ref::<CommandError>().unwrap();
            assert_eq!(error.code(), "clap_unavailable");
            for part in ["r1", "i1", id] {
                assert!(error.message().contains(part), "{error}");
            }
        }
        assert_eq!(fs::read(&destination).unwrap(), b"keep me");
        execute(&project, "measure", &["--track", "t1"]).unwrap();
    }
    song["tracks"][0]["muted"] = json!(true);
    let project = load(dir, &song);
    execute(&project, "render", &render).unwrap();
    assert_eq!(
        execute(&project, "measure", &["--return", "r1"]).unwrap()["silent"],
        true
    );
    song["tracks"][0]["muted"] = json!(false);
    song["tracks"][0]["sends"] = json!([]);
    execute(&load(dir, &song), "render", &render).unwrap();
}

#[test]
fn endless_effect_stops_after_the_host_and_render_quiet_windows() {
    if !plugin::in_fixture("endless_effect_stops_after_the_host_and_render_quiet_windows") {
        return;
    }
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut song = song();
    add_insert(&mut song, "ff.effect.endless");
    let wet = wav(dir, &load(dir, &song), &[]);
    let last = last_audible(&wet);
    assert!(last > RATE as usize);
    // Count two seconds from the last audible sample in plugin time, then round up
    // to the end of that block. Its last frame is the first of the render's quiet window.
    let plugin_quiet = last + 1 - BLOCK + 2 * RATE as usize;
    let block_end = plugin_quiet.div_ceil(BLOCK) * BLOCK;
    assert_eq!(wet.frames.len(), block_end - 1 + RATE as usize / 10);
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
