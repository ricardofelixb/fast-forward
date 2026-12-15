//! Inspect and import source audio without opening devices.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use ff_core::{Project, TrackKind};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::tempdir;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ff-engine/tests/fixtures");

#[path = "support/live.rs"]
mod live;
use live::project as project_fixture;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut ff = Command::new(env!("CARGO_BIN_EXE_ff"));
    ff.current_dir(dir).env("XDG_RUNTIME_DIR", ".").args(args);
    ff
}

fn ok(mut command: Command) -> Vec<u8> {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn batch(dir: &Path, input: &str) -> Output {
    let mut child = ff(dir, &["-p", "song.ffp", "batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("ff starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.as_bytes())
        .expect("write batch");
    child.wait_with_output().expect("ff exits")
}

#[test]
fn sample_set_copies_and_lists_a_playable_sampler_and_works_in_batches() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let run = |args: &[&str]| {
        let mut command = ff(path, &["-p", "song.ffp"]);
        command.args(args);
        command
    };
    ok(ff(path, &["project", "new", "song.ffp"]));
    for args in [
        &["patch", "new", "mypad"][..],
        &["block", "add", "mypad", "sampler"],
        &["block", "add", "mypad", "amp"],
        &["cable", "add", "mypad", "sampler1.out", "amp1.in"],
        &["cable", "add", "mypad", "amp1.out", "out.in"],
        &["track", "patch", "t1", "mypad"],
        &["note", "add", "t1", "C4", "0", "1"],
    ] {
        ok(run(args));
    }
    let fixture = Path::new(FIXTURES).join("tone-stereo.flac");
    let read = |args: &[&str]| {
        let mut command = run(args);
        command.arg("--json");
        serde_json::from_slice::<Value>(&ok(command)).unwrap()
    };
    assert_eq!(
        read(&[
            "sample",
            "set",
            "mypad",
            "sampler1",
            fixture.to_str().unwrap()
        ]),
        json!({"block":"sampler1", "patch":"mypad", "sample":"audio/tone-stereo.flac"})
    );
    assert_eq!(
        fs::read(path.join("audio/tone-stereo.flac")).unwrap(),
        fs::read(fixture).unwrap()
    );
    assert!(read(&["measure"])["peak_dbfs"].is_number());
    assert_eq!(
        read(&["audio", "list"])["files"][0]["used_by"],
        json!(["mypad.sampler1"])
    );
    assert_cmd_snapshot!(
        "sample_set",
        run(&[
            "sample",
            "set",
            "mypad",
            "sampler1",
            "audio/tone-stereo.flac"
        ])
    );
    assert_cmd_snapshot!("sampler_catalog", run(&["blocks"]));

    let reply = batch(
        path,
        "{\"cmd\":\"patch new\",\"args\":{\"name\":\"choir\"}}\n{\"cmd\":\"block add\",\"args\":{\"patch\":\"choir\",\"kind\":\"sampler\"}}\n{\"cmd\":\"sample set\",\"args\":{\"patch\":\"choir\",\"block\":\"sampler1\",\"file\":\"audio/tone-stereo.flac\"}}\n",
    );
    assert!(
        reply.status.success(),
        "{}",
        String::from_utf8_lossy(&reply.stderr)
    );
    assert_eq!(
        read(&["audio", "list"])["files"][0]["used_by"],
        json!(["choir.sampler1", "mypad.sampler1"])
    );
}

#[test]
fn scoped_measure_uses_a_sample_reached_only_through_a_kit() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    let fixture = Path::new(FIXTURES).join("tone-stereo.flac");
    for args in [
        &["patch", "new", "mypad"][..],
        &["block", "add", "mypad", "sampler"],
        &[
            "sample",
            "set",
            "mypad",
            "sampler1",
            fixture.to_str().unwrap(),
        ],
        &["cable", "add", "mypad", "sampler1.out", "out.in"],
        &["kit", "new", "beats"],
        &["kit", "pad", "set", "beats", "36", "mypad", "--pitch", "C4"],
        &["track", "patch", "t1", "beats"],
        &["note", "add", "t1", "36", "0", "1"],
        &["return", "add", "space", "--effect", "reverb"],
        &["send", "set", "t1", "r1", "-6"],
    ] {
        let mut edit = ff(path, &["-p", "song.ffp"]);
        edit.args(args);
        ok(edit);
    }
    for (scope, id) in [("--track", "t1"), ("--return", "r1")] {
        let measure = || {
            serde_json::from_slice::<Value>(&ok(ff(
                path,
                &["-p", "song.ffp", "measure", scope, id, "--json"],
            )))
            .unwrap()
        };
        let first = measure();
        assert!(first["peak_dbfs"].is_number());
        assert_eq!(first["clipped_samples"], 0);
        assert_eq!(measure(), first);
    }
}

#[test]
fn sample_set_rejects_invalid_targets_and_keeps_factory_references_intact() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    for args in [
        ["patch", "new", "mypad", "--from", "init"],
        ["block", "add", "mypad", "sampler", "--id=s"],
    ] {
        let mut command = ff(path, &["-p", "song.ffp"]);
        command.args(args);
        ok(command);
    }
    for (patch, block, file, code) in [
        ("init", "sampler1", "not-there.wav", "factory_patch"),
        ("mypad", "osc1", "not-there.wav", "invalid_command"),
        ("mypad", "s", "factory:nope", "unknown_sample"),
    ] {
        let reply = ff(
            path,
            &[
                "-p", "song.ffp", "sample", "set", patch, block, file, "--json",
            ],
        )
        .output()
        .unwrap();
        assert_eq!(reply.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&reply.stderr).unwrap();
        assert_eq!(error["error"]["code"], code);
    }
    assert!(!path.join("audio").exists());
}

#[test]
fn info_reads_relative_paths_without_a_project() {
    let dir = tempdir().unwrap();
    let recordings = dir.path().join("recordings");
    fs::create_dir(&recordings).unwrap();
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.flac"),
        recordings.join("tone-stereo.flac"),
    )
    .unwrap();
    let command = || {
        ff(
            dir.path(),
            &["audio", "info", "recordings/tone-stereo.flac"],
        )
    };
    let output = command().arg("--json").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        info,
        json!({
            "file": "tone-stereo.flac", "format": "flac", "channels": 2,
            "rate": 44_100, "frames": 22_050, "seconds": 0.5,
        })
    );
    assert_cmd_snapshot!("audio_info", command());
}

fn write_tempo_wav(file: &Path, sample: impl Fn(u32) -> f32) {
    let mut wav = hound::WavWriter::create(
        file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .expect("create WAV");
    for frame in 0..80_000 {
        wav.write_sample(sample(frame)).expect("write sample");
    }
    wav.finalize().expect("finish WAV");
}

#[test]
fn audio_measure_reads_native_rate_and_only_the_requested_seconds() {
    let root = live::dirs();
    let root = root.path();
    let client = root.join("client");
    write_tempo_wav(&client.join("take.wav"), |frame| {
        if (8_000..16_000).contains(&frame) {
            0.5 * (std::f32::consts::TAU * (frame % 32) as f32 / 32.0).sin()
        } else {
            0.0
        }
    });
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.mp3"),
        client.join("tone.mp3"),
    )
    .unwrap();
    let args = ["audio", "measure", "take.wav", "--from", "1", "--to", "2"];
    let mut wav = ff(&client, &args);
    wav.arg("--json");
    let stdout = ok(wav);
    let wav: Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(wav["file"], "take.wav");
    assert_eq!(wav["rate"], 8_000);
    assert_eq!(wav["from"], 1.0);
    assert_eq!(wav["to"], 2.0);
    assert_eq!(wav["duration_s"], 1.0);
    assert!((wav["rms_dbfs"].as_f64().unwrap() + 9.03).abs() < 0.01);
    assert!(wav["low_mid_db"].as_f64().unwrap() > -0.5);
    assert!(wav["high_db"].is_null());

    let mut mp3 = ff(
        &client,
        &[
            "audio", "measure", "tone.mp3", "--from", "0.1", "--to", "0.3",
        ],
    );
    mp3.arg("--json");
    let mp3: Value = serde_json::from_slice(&ok(mp3)).unwrap();
    assert_eq!(mp3["rate"], 44_100);
    assert_eq!(mp3["duration_s"], 0.2);
    assert!(mp3["rms_dbfs"].is_number());

    for (from, to) in [("2", "2"), ("9", "11"), ("1", "1.00001")] {
        let reply = ff(
            &client,
            &[
                "audio", "measure", "take.wav", "--from", from, "--to", to, "--json",
            ],
        )
        .output()
        .unwrap();
        assert_eq!(reply.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&reply.stderr).unwrap();
        assert_eq!(error["error"]["code"], "invalid_argument");
    }
    let text = String::from_utf8(ok(ff(&client, &args))).unwrap();
    assert!(text.contains("low-mid"));
    assert_eq!(
        ok(ff(&client, &["audio", "measure", "take.wav", "--to", "1"])),
        b"silent\n"
    );

    project_fixture::save_empty(&root.join("server/song.ffp"));
    let _live = live::Live::start_with_project(root, Some("song.ffp"));
    let mut live_json = live::ff(root, "client", &args);
    live_json.arg("--json");
    assert_eq!(ok(live_json), stdout);
}

#[test]
fn audio_tempo_reports_the_same_pulse_offline_on_disk_and_live() {
    let root = live::dirs();
    let root = root.path();
    let recordings = root.join("client/recordings");
    fs::create_dir(&recordings).unwrap();
    write_tempo_wav(&recordings.join("take.wav"), |frame| {
        if frame >= 2000 && (frame - 2000) % 4000 < 80 {
            0.8
        } else {
            0.0
        }
    });
    let args = ["audio", "tempo", "recordings/take.wav"];
    let offline = || ff(&root.join("client"), &args);
    let offline_json = || {
        let mut command = offline();
        command.arg("--json");
        command
    };
    let stdout = ok(offline_json());
    let report: Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(report["file"], "take.wav");
    assert_eq!(report["seconds"], 10.0);
    assert_eq!(report["bpm"], 120.0);
    assert_eq!(report["first_onset_s"], 0.25);
    assert_eq!(report["beats"], 20.0);
    let confidence = report["confidence"].as_f64().unwrap();
    assert!(confidence > 0.5 && confidence <= 1.0, "{confidence}");
    assert_cmd_snapshot!("audio_tempo_text", offline());
    assert_cmd_snapshot!("audio_tempo_json", offline_json());

    project_fixture::save_empty(&root.join("server/song.ffp"));
    let mut disk = live::ff(root, "client", &["-p", "../server/song.ffp"]);
    disk.args(args).arg("--json");
    assert_eq!(ok(disk), stdout);

    let _live = live::Live::start_with_project(root, Some("song.ffp"));
    let live_json = || {
        let mut command = live::ff(root, "client", &args);
        command.arg("--json");
        command
    };
    assert_eq!(ok(live_json()), stdout);
    let mut half = live_json();
    half.args(["--near", "60"]);
    let report: Value = serde_json::from_slice(&ok(half)).unwrap();
    assert_eq!(report["bpm"], 60.0);
    assert_eq!(report["beats"], 10.0);
}

#[test]
fn audio_tempo_succeeds_without_a_pulse() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    write_tempo_wav(&path.join("silence.wav"), |_| 0.0);
    write_tempo_wav(&path.join("held.wav"), |frame| {
        (std::f32::consts::TAU * (frame % 200) as f32 * 11.0 / 200.0).sin()
    });
    for file in ["silence.wav", "held.wav"] {
        let args = ["audio", "tempo", file];
        let mut command = ff(path, &args);
        command.arg("--json");
        let report: Value = serde_json::from_slice(&ok(command)).unwrap();
        assert!(report["bpm"].is_null());
        assert!(report["confidence"].is_null());
        assert!(report["beats"].is_null());
        if file == "silence.wav" {
            assert!(report["first_onset_s"].is_null());
        }
        assert_eq!(ok(ff(path, &args)), b"No steady pulse found.\n");
    }
}

#[test]
fn audio_tempo_refuses_a_missing_file_and_an_invalid_hint() {
    let dir = tempdir().unwrap();
    for (flags, code) in [
        (&[][..], "audio_not_found"),
        (&["--near", "0"][..], "invalid_argument"),
    ] {
        let output = ff(dir.path(), &["audio", "tempo", "missing.wav", "--json"])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], code, "{error}");
    }
}

#[test]
fn audio_compare_reports_an_edited_bar_and_its_release_tail() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let run = |args: &[&str]| ff(path, &[&["-p", "song.ffp"], args].concat());
    let render = |file, bits| {
        ok(run(&[
            "render", file, "--from", "4", "--to", "16", "--tail", "0", "--bits", bits,
        ]));
    };
    ok(ff(path, &["project", "new", "song.ffp"]));
    ok(run(&["tempo", "set", "96"]));
    ok(run(&["note", "add", "t1", "C4", "4", "1"]));
    ok(run(&["note", "add", "t1", "G4", "11.75", "0.25"]));
    fs::create_dir(path.join("renders")).unwrap();
    render("renders/before.wav", "32f");
    render("renders/again.wav", "32f");

    let compare = |other| {
        run(&[
            "audio",
            "compare",
            "renders/before.wav",
            other,
            "--from",
            "4",
        ])
    };
    let mut same = compare("renders/again.wav");
    same.arg("--json");
    let identical: Value = serde_json::from_slice(&ok(same)).unwrap();
    assert_eq!(identical["identical"], true);
    assert_eq!(identical["windows"], 3);
    assert_eq!(identical["changed"], json!([]));
    assert_eq!(
        ok(compare("renders/again.wav")),
        b"The files are identical.\n"
    );

    render("renders/24bit.wav", "24");
    let mut quantized = compare("renders/24bit.wav");
    quantized.args(["--json", "--window", "2"]);
    let quantized: Value = serde_json::from_slice(&ok(quantized)).unwrap();
    assert_eq!(quantized["identical"], false);
    assert_eq!(quantized["windows"], 6);
    assert_ne!(quantized["changed"], json!([]));
    let changed = quantized["changed"].as_array().unwrap();
    assert!(
        changed
            .iter()
            .all(|row| row["residual_dbfs"].as_f64().unwrap() < -100.0)
    );

    ok(run(&["note", "set", "n2", "--vel", "64"]));
    render("renders/after.wav", "32f");
    let after = || compare("renders/after.wav");
    let after_json = || {
        let mut cmd = after();
        cmd.arg("--json");
        cmd
    };
    let report: Value = serde_json::from_slice(&ok(after_json())).unwrap();
    assert_eq!(report["identical"], false);
    assert_eq!(report["windows"], 3);
    assert_eq!(report["tempo"], 96.0);
    let ranges: Vec<_> = report["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| json!([row["from"], row["to"]]))
        .collect();
    assert_eq!(ranges, [json!([8.0, 12.0]), json!([12.0, 16.0])]);
    assert_cmd_snapshot!("audio_compare_text", after());
    assert_cmd_snapshot!("audio_compare_json", after_json());
}

#[test]
fn audio_compare_resolves_both_relative_paths_from_the_live_client() {
    let root = live::dirs();
    let root = root.path();
    for file in ["a.flac", "b.flac"] {
        fs::copy(
            Path::new(FIXTURES).join("tone-stereo.flac"),
            root.join("client").join(file),
        )
        .unwrap();
    }
    let _live = live::Live::start(root);
    ok(live::ff(root, "client", &["tempo", "set", "96"]));
    let output = live::run(root, &["audio", "compare", "a.flac", "b.flac", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["a"], "a.flac");
    assert_eq!(report["b"], "b.flac");
    assert_eq!(report["tempo"], 96.0);
    assert_eq!(report["identical"], true);
}

#[test]
fn audio_compare_errors_do_not_print_a_partial_report() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.flac"),
        path.join("44k.flac"),
    )
    .unwrap();
    ok(ff(path, &["-p", "song.ffp", "render", "48k.wav"]));
    fs::write(path.join("not-audio.txt"), b"not audio").unwrap();
    for (args, code) in [
        (&["44k.flac"][..], "compare_mismatch"),
        (&["missing.wav"][..], "audio_not_found"),
        (&["not-audio.txt"][..], "unsupported_audio"),
        (&["48k.wav", "--window", "0"][..], "invalid_argument"),
        (&["48k.wav", "--from", "-1"][..], "invalid_argument"),
    ] {
        let output = ff(path, &["-p", "song.ffp", "audio", "compare", "48k.wav"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], code, "{args:?}: {error}");
        let hint = error["error"]["hint"].as_str().unwrap();
        assert_ne!(hint, "");
        if code == "compare_mismatch" {
            assert!(hint.contains("--rate"));
        }
    }
}

#[test]
fn missing_audio_names_the_file_and_suggests_checking_the_path() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    for args in [
        &["audio", "info", "samples/missing.wav"][..],
        &["-p", "song.ffp", "audio", "import", "samples/missing.wav"],
    ] {
        let output = ff(path, args).arg("--json").output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(
            error["error"],
            json!({
                "code": "audio_not_found",
                "message": "audio file missing.wav was not found.",
                "hint": "Check the path to the audio file.",
            })
        );
    }
}

#[test]
fn imports_from_another_working_directory_and_adds_to_existing_audio_tracks() {
    let tmp = tempdir().unwrap();
    let client = tmp.path().join("client");
    let project = tmp.path().join("project");
    fs::create_dir(&client).unwrap();
    fs::create_dir(&project).unwrap();
    let fixture = Path::new(FIXTURES).join("tone-stereo.flac");
    fs::copy(&fixture, client.join("tone-stereo.flac")).unwrap();
    project_fixture::save_empty(&project.join("song.ffp"));
    let args = [
        "-p",
        "../project/song.ffp",
        "audio",
        "import",
        "tone-stereo.flac",
    ];
    assert_cmd_snapshot!("audio_import_json", ff(&client, &args).arg("--json"));
    assert_cmd_snapshot!(
        "audio_import_text",
        ff(&client, &args).args(["--track", "t1", "--start", "4", "--length", "2"])
    );
    fs::remove_file(client.join("tone-stereo.flac")).unwrap();
    assert_eq!(
        fs::read(project.join("audio/tone-stereo.flac")).unwrap(),
        fs::read(fixture).unwrap()
    );
    let song = Project::load(&project.join("song.ffp")).unwrap();
    assert_eq!(song.tracks().len(), 1);
    let track = song.track("t1").unwrap();
    assert_eq!(
        (track.name(), track.kind()),
        ("tone-stereo", TrackKind::Audio)
    );
    let clips = track.clips();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].id(), "c1");
    assert_eq!(clips[0].length().beats().to_bits(), 1.0_f64.to_bits());
    assert_eq!(clips[1].id(), "c2");
    assert_eq!(clips[1].start().beats().to_bits(), 4.0_f64.to_bits());
    assert_eq!(clips[1].length().beats().to_bits(), 2.0_f64.to_bits());
}

#[test]
fn audio_list_groups_references_and_probes_each_file() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    ok(ff(root, &["project", "new", "song.ffp"]));
    for file in ["tone-stereo.flac", "tone-stereo.flac", "tone-mono.wav"] {
        let source = Path::new(FIXTURES).join(file);
        ok(ff(
            root,
            &[
                "-p",
                "song.ffp",
                "audio",
                "import",
                source.to_str().unwrap(),
            ],
        ));
    }
    let command = || ff(root, &["-p", "song.ffp", "audio", "list"]);
    let rows = || {
        let mut command = command();
        command.arg("--json");
        serde_json::from_slice::<Value>(&ok(command)).unwrap()
    };
    let expected = json!({"files": [
        {"file": "audio/tone-mono.wav", "status": "ok", "seconds": 0.5, "used_by": ["c3"]},
        {"file": "audio/tone-stereo.flac", "status": "ok", "seconds": 0.5, "used_by": ["c1", "c2"]}
    ]});
    assert_eq!(rows(), expected);
    assert_cmd_snapshot!("audio_list", command());

    fs::remove_file(root.join("audio/tone-stereo.flac")).unwrap();
    fs::write(root.join("audio/tone-mono.wav"), "not audio").unwrap();
    let mut expected = expected;
    for (i, status) in ["unreadable", "missing"].into_iter().enumerate() {
        expected["files"][i]["status"] = json!(status);
        expected["files"][i]["seconds"] = Value::Null;
    }
    assert_eq!(rows(), expected);
}

#[test]
fn names_tracks_after_the_source_even_when_the_copy_needs_a_suffix() {
    let dir = tempdir().unwrap();
    let source = tempdir().unwrap();
    let file = source.path().join("loop.wav");
    let args = ["-p", "song.ffp", "audio", "import", file.to_str().unwrap()];
    project_fixture::save_empty(&dir.path().join("song.ffp"));
    fs::copy(Path::new(FIXTURES).join("tone-mono.wav"), &file).unwrap();
    ok(ff(dir.path(), &args));
    fs::copy(Path::new(FIXTURES).join("tone-stereo.flac"), &file).unwrap();
    ok(ff(dir.path(), &args));

    let song = Project::load(&dir.path().join("song.ffp")).unwrap();
    let track = song.track("t2").unwrap();
    assert_eq!(track.clips()[0].audio().unwrap().file(), "audio/loop-2.wav");
    assert_eq!(track.name(), "loop");
}

#[test]
fn refuses_to_import_onto_a_note_track_without_copying_or_saving() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    let song = path.join("song.ffp");
    let before = fs::read(&song).unwrap();
    let fixture = Path::new(FIXTURES).join("tone-mono.wav");
    let output = ff(
        path,
        &[
            "-p",
            "song.ffp",
            "audio",
            "import",
            fixture.to_str().unwrap(),
            "--track",
            "t1",
            "--json",
        ],
    )
    .output()
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "note_track");
    assert_eq!(fs::read(song).unwrap(), before);
    assert!(!path.join("audio").exists());
}

#[test]
fn batch_checks_the_target_added_on_an_earlier_line_before_copying() {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::copy(
        Path::new(FIXTURES).join("tone-mono.wav"),
        root.path().join("loop.wav"),
    )
    .unwrap();
    project_fixture::save_empty(&project.join("song.ffp"));
    let output = batch(
        &project,
        r#"{"cmd":"track add","args":{"name":"lead"}}
{"cmd":"audio import","args":{"track":"t1","file":"../loop.wav"}}
"#,
    );
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "note_track");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("line 2 (audio import):")
    );
    assert!(!project.join("audio").exists());
    assert_eq!(
        Project::load(&project.join("song.ffp")).unwrap().tracks(),
        []
    );
}

#[test]
fn overlapping_imports_do_not_copy_in_single_commands_or_batches() {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    for (name, destination) in [
        ("tone-mono.wav", project.as_path()),
        ("tone-stereo.ogg", root.path()),
        ("tone-stereo.flac", root.path()),
    ] {
        fs::copy(Path::new(FIXTURES).join(name), destination.join(name)).unwrap();
    }
    project_fixture::save_empty(&project.join("song.ffp"));
    let import = |file| ff(&project, &["-p", "song.ffp", "audio", "import", file]);
    let mut initial = import("tone-mono.wav");
    initial.args(["--start", "0.5"]);
    ok(initial);
    let song = project.join("song.ffp");
    let before = fs::read(&song).unwrap();
    let single = import("../tone-stereo.ogg")
        .args(["--track", "t1", "--json"])
        .output()
        .unwrap();
    let staged = batch(
        &project,
        r#"{"cmd":"clip move","args":{"clip":"c1","start":4}}
{"cmd":"audio import","args":{"track":"t1","file":"../tone-stereo.flac","start":3.5}}
"#,
    );
    for (output, message_prefix) in [(single, "clip c2"), (staged, "line 2 (audio import):")] {
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "clip_overlap");
        let message = error["error"]["message"].as_str().unwrap();
        assert!(message.starts_with(message_prefix), "{message}");
    }
    assert_eq!(fs::read(song).unwrap(), before);
    let copies = ["audio/tone-stereo.ogg", "audio/tone-stereo.flac"];
    assert_eq!(copies.map(|file| project.join(file).exists()), [false; 2]);
}

#[test]
fn prepares_each_import_in_a_batch_and_reports_the_failed_line() {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::copy(
        Path::new(FIXTURES).join("tone-mono.wav"),
        root.path().join("loop.wav"),
    )
    .unwrap();
    let song = project.join("song.ffp");
    project_fixture::save_empty(&song);
    let before = fs::read(&song).unwrap();
    let failed = batch(
        &project,
        r#"{"cmd":"audio import","args":{"file":"../loop.wav"}}
{"cmd":"audio import","args":{"file":"missing.wav"}}
"#,
    );
    assert_eq!(failed.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["error"]["code"], "audio_not_found");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("line 2 (audio import):")
    );
    assert_eq!(fs::read(&song).unwrap(), before);

    let applied = batch(
        &project,
        r#"{"cmd":"track add","args":{"name":"drums","audio":true}}
{"cmd":"audio import","args":{"track":"t1","file":"../loop.wav"}}
{"cmd":"tempo set","args":{"bpm":90}}
{"cmd":"audio import","args":{"track":"t1","file":"../loop.wav","start":4}}
"#,
    );
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&applied.stdout).unwrap(),
        json!({"applied":4})
    );
    let saved = Project::load(&song).unwrap();
    let clips = saved.track("t1").unwrap().clips();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].length().beats().to_bits(), 1.0_f64.to_bits());
    assert_eq!(clips[1].length().beats().to_bits(), 0.75_f64.to_bits());
}

#[test]
fn muted_audio_clips_do_not_extend_the_default_render_range() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    project_fixture::save_empty(&path.join("song.ffp"));
    fs::copy(
        Path::new(FIXTURES).join("tone-mono.wav"),
        path.join("loop.wav"),
    )
    .unwrap();
    let run = |args: &[&str]| ff(path, &[&["-p", "song.ffp"], args].concat());
    let read = |args: &[&str]| -> Value {
        serde_json::from_slice(&ok(run(&[args, &["--json"]].concat()))).unwrap()
    };
    let render = |file| read(&["render", file, "--tail", "0"]);
    let measure = || read(&["measure", "--track", "t1"]);
    let overview = || read(&["overview"]);
    ok(run(&["tempo", "set", "120"]));
    ok(run(&["audio", "import", "loop.wav"]));
    ok(run(&["clip", "loop", "c1", "4"]));
    let baseline = measure();
    assert_eq!(baseline["to"], 4.0);
    assert!(baseline["rms_dbfs"].is_number());

    ok(run(&["clip", "copy", "c1", "32"]));
    ok(run(&["clip", "mute", "c2", "on"]));
    let rendered = render("audible.wav");
    let measured = measure();
    let summary = overview();
    assert_eq!(
        (&rendered["duration_s"], &measured["to"], &summary["bars"]),
        (&json!(2.0), &json!(4.0), &json!(1))
    );
    assert_eq!(measured, baseline);

    ok(run(&["clip", "mute", "c1", "on"]));
    let silent = render("silent.wav");
    assert_eq!(silent["duration_s"], 0.1);
    assert!(silent["peak_dbfs"].is_null());
    assert_eq!(measure()["to"], 0.0);
    assert_eq!(overview()["bars"], 0);
}

#[test]
fn source_tempo_round_trips_and_legacy_clips_keep_native_speed() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.flac"),
        path.join("tone.flac"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut cmd = ff(path, &["-p", "song.ffp"]);
        cmd.args(args);
        cmd
    };
    let clips = || {
        let reply: Value = serde_json::from_slice(&ok(run(&["clip", "list", "--json"]))).unwrap();
        reply["clips"][0].clone()
    };
    let render = |file| {
        ok(run(&["render", file, "--tail", "0", "--bits", "32f"]));
        hound::WavReader::open(path.join(file))
            .unwrap()
            .samples::<f32>()
            .take(4096)
            .map(|sample| sample.unwrap().to_bits())
            .collect::<Vec<_>>()
    };
    ok(run(&["tempo", "set", "125"]));
    ok(run(&["master", "limiter", "off"]));
    ok(run(&["audio", "import", "tone.flac", "--track", "t2"]));
    assert_eq!(clips()["source_tempo"], 125.0);
    let native = render("native.wav");
    assert_eq!(native.len(), 4096);

    let song = path.join("song.ffp");
    let mut saved: Value = serde_json::from_slice(&fs::read(&song).unwrap()).unwrap();
    assert_eq!(saved["format_version"], 2);
    let audio = &mut saved["tracks"][1]["clips"][0]["audio"];
    assert_eq!(
        audio.as_object_mut().unwrap().remove("source_tempo"),
        Some(json!(125.0))
    );
    fs::write(&song, serde_json::to_vec(&saved).unwrap()).unwrap();
    ok(run(&["tempo", "set", "100"]));
    assert!(clips().get("source_tempo").is_none());
    assert_eq!(render("legacy.wav"), native);

    ok(run(&["audio", "source-tempo", "c1", "125"]));
    assert_eq!(clips()["source_tempo"], 125.0);
    assert_ne!(render("stretched.wav"), native);
    ok(run(&["audio", "source-tempo", "c1"]));
    assert!(clips().get("source_tempo").is_none());
    assert_eq!(render("cleared.wav"), native);
}

#[test]
fn audio_swing_round_trips_and_appears_in_clip_list_and_state() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.flac"),
        path.join("loop.flac"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut cmd = ff(path, &["-p", "song.ffp"]);
        cmd.args(args);
        cmd
    };
    let read = |args: &[&str]| serde_json::from_slice::<Value>(&ok(run(args))).unwrap();
    ok(run(&["audio", "import", "loop.flac", "--track", "t2"]));
    let swing = |amount| ["audio", "swing", "c1", "--grid", "1/8", "--amount", amount];
    ok(run(&swing("85.5")));
    let settings = json!({"grid": "1/8", "amount": 85.5});
    assert_eq!(
        read(&["clip", "list", "--json"])["clips"][0]["swing"],
        settings
    );
    assert_eq!(
        read(&["state", "--json"])["tracks"][1]["clips"][0]["audio"]["swing"],
        settings
    );
    ok(run(&swing("0")));
    assert!(
        read(&["clip", "list", "--json"])["clips"][0]
            .get("swing")
            .is_none()
    );
    assert!(
        read(&["state", "--json"])["tracks"][1]["clips"][0]["audio"]
            .get("swing")
            .is_none()
    );
}

#[test]
fn render_and_measure_include_imports_and_report_missing_sources() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    ok(ff(path, &["project", "new", "song.ffp"]));
    fs::copy(
        Path::new(FIXTURES).join("tone-stereo.flac"),
        path.join("loop.flac"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut cmd = ff(path, &["-p", "song.ffp"]);
        cmd.args(args);
        cmd
    };
    ok(run(&[
        "audio",
        "import",
        "loop.flac",
        "--track",
        "t2",
        "--start",
        "1",
    ]));
    let measure: Value = serde_json::from_slice(&ok(run(&["measure", "--json"]))).unwrap();
    assert!((measure["peak_dbfs"].as_f64().unwrap() + 6.0).abs() < 0.3);
    let render: Value = serde_json::from_slice(&ok(run(&["render", "out.wav", "--json"]))).unwrap();
    assert!((render["peak_dbfs"].as_f64().unwrap() + 6.0).abs() < 0.3);
    assert!(path.join("out.wav").is_file());
    let clips = || {
        serde_json::from_slice::<Value>(&ok(run(&["clip", "list", "--json"])))
            .expect("valid clip JSON")
    };
    assert_eq!(clips()["clips"][0]["missing"], false);

    ok(run(&["tempo", "set", "124"]));
    let scoped = |name| {
        serde_json::from_slice::<Value>(&ok(run(&[name, "--track", "t2", "--tail", "0", "--json"])))
            .unwrap()
    };
    let original = scoped("measure");
    let spectrum = scoped("spectrum");
    let clip = clips();
    let id = clip["clips"][0]["id"].as_str().unwrap();
    ok(run(&["audio", "pitch", id, "-2", "--cents", "15"]));
    let shifted = scoped("measure");
    assert!(shifted["centroid_hz"].as_f64().unwrap() < original["centroid_hz"].as_f64().unwrap());
    assert_ne!(scoped("spectrum"), spectrum);
    ok(run(&[
        "render",
        "shifted.wav",
        "--rate",
        "48000",
        "--bits",
        "32f",
        "--tail",
        "0",
    ]));
    let file: Value = serde_json::from_slice(&ok(ff(
        path,
        &["audio", "measure", "shifted.wav", "--json"],
    )))
    .unwrap();
    let rms = |value: &Value| value["rms_dbfs"].as_f64().unwrap();
    assert!((rms(&shifted) - rms(&file)).abs() < 1e-6);

    fs::remove_file(path.join("loop.flac")).unwrap();
    for args in [
        &["render", "missing.wav", "--json"][..],
        &["measure", "--json"],
    ] {
        let output = run(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "missing_audio");
        assert_eq!(
            error["error"]["hint"],
            "Put the files back or import them again; fast-forward audio list shows every file."
        );
    }
    assert!(!path.join("missing.wav").exists());
    assert_eq!(clips()["clips"][0]["missing"], true);
    assert_cmd_snapshot!("render_missing_audio", run(&["render", "missing.wav"]));
}

#[test]
fn unsupported_files_return_a_structured_error() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("kick.aiff"), b"not supported").unwrap();
    let output = ff(dir.path(), &["audio", "info", "kick.aiff", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"],
        json!({
            "code": "unsupported_audio",
            "message": "kick.aiff is not a WAV, FLAC, MP3 or Ogg Vorbis file.",
            "hint": "Convert it to WAV or FLAC first.",
        })
    );
}
