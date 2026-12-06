//! Patch files, sample-accurate WAV ranges and factory racks exercised through the CLI.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ff_core::{Command as Edit, Document, Project};
use hound::{SampleFormat, WavReader};
use serde_json::{Value, json};
use tempfile::tempdir;

#[path = "support/live.rs"]
mod live;

fn ff(dir: &Path, args: &[&str]) -> Output {
    invoke(Path::new(env!("CARGO_BIN_EXE_ff")), dir, args)
}

fn invoke(bin: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(bin)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("test binary can run")
}

fn run(dir: &Path, args: &[&str]) -> Value {
    run_at(Path::new(env!("CARGO_BIN_EXE_ff")), dir, args)
}

fn run_at(bin: &Path, dir: &Path, args: &[&str]) -> Value {
    json_ok(&invoke(bin, dir, &[args, &["--json"]].concat()), args)
}

fn json_ok(output: &Output, args: &[&str]) -> Value {
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI prints JSON")
}

#[test]
fn patch_file_round_trips_and_import_has_one_undo_step() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    run(dir, &["project", "new", "other.ffp"]);
    run(
        dir,
        &[
            "-p", "song.ffp", "patch", "new", "pad", "--from", "warm-pad",
        ],
    );
    let source = fs::read(dir.join("song.ffp")).unwrap();
    run(
        dir,
        &["-p", "song.ffp", "patch", "export", "pad", "pad.json"],
    );
    assert_eq!(source, fs::read(dir.join("song.ffp")).unwrap());
    let path = dir.join("pad.json");
    let patch: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(patch["format"], "fast-forward-patch");
    assert_eq!(patch["format_version"], 1);
    let import = ["-p", "other.ffp", "patch", "import", "pad.json"];
    run(dir, &import);
    let original = Project::load(&dir.join("song.ffp")).unwrap();
    let imported = Project::load(&dir.join("other.ffp")).unwrap();
    assert_eq!(
        original.patch("pad").unwrap(),
        imported.patch("pad").unwrap()
    );
    let duplicate = ff(dir, &import);
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("--as"));
    run(dir, &[&import[..], &["--as", "copy"]].concat());
    assert!(
        Project::load(&dir.join("other.ffp"))
            .unwrap()
            .patch("copy")
            .is_ok()
    );

    let mut doc = Document::new(Project::new("Undo"));
    let cmd = Edit::parse_wire(json!({"cmd":"patch import","args":{"file":path}})).unwrap();
    doc.execute(cmd).unwrap();
    assert_eq!(doc.revision(), 1);
    assert!(doc.project().patch("pad").is_ok());
    doc.undo().unwrap();
    assert!(doc.project().patch("pad").is_err());
    doc.redo().unwrap();
    assert_eq!(
        doc.project().patch("pad").unwrap(),
        imported.patch("pad").unwrap()
    );
}

#[test]
fn ranged_24_bit_render_keeps_voice_and_effect_history() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let edit = |args: &[&str]| run(dir, &[&["-p", "song.ffp"], args].concat());
    edit(&["patch", "new", "pad", "--from", "warm-pad"]);
    edit(&["track", "add", "Pad", "--patch", "pad"]);
    edit(&["note", "add", "t1", "C4", "0", "6"]);
    edit(&["note", "add", "t1", "E4", "3", "6"]);
    let invalid = ff(
        dir,
        &[
            "-p",
            "song.ffp",
            "cable",
            "add",
            "pad",
            "reverb1.out",
            "filter1.in",
        ],
    );
    assert_eq!(invalid.status.code(), Some(1));
    let error = String::from_utf8_lossy(&invalid.stderr);
    assert!(
        error.contains("track") && error.contains("voice"),
        "{error}"
    );
    edit(&["render", "full.wav", "--rate", "44100", "--bits", "24"]);
    let report = edit(&[
        "render",
        "range.wav",
        "--from",
        "4",
        "--to",
        "8",
        "--tail",
        "0",
        "--rate",
        "44100",
        "--bits",
        "24",
    ]);
    assert_eq!(report["file"], "range.wav");
    assert_eq!(report["rate"], 44_100);
    assert_eq!(report["bits"], "24");
    assert_eq!(report["duration_s"], 2.0);
    assert_eq!(report["clipped_samples"], 0);
    assert_eq!(report.as_object().unwrap().len(), 6);
    let mut range = WavReader::open(dir.join("range.wav")).unwrap();
    assert_eq!(range.spec().sample_rate, 44_100);
    assert_eq!(range.spec().bits_per_sample, 24);
    assert_eq!(range.spec().sample_format, SampleFormat::Int);
    assert_eq!(range.duration(), 88_200);
    let mut full = WavReader::open(dir.join("full.wav")).unwrap();
    full.seek(88_200).unwrap();
    let range: Vec<_> = range
        .samples::<i32>()
        .map(|sample| sample.unwrap())
        .collect();
    let full: Vec<_> = full
        .samples::<i32>()
        .take(range.len())
        .map(|sample| sample.unwrap())
        .collect();
    assert_eq!(range, full);
}

#[test]
fn integer_render_counts_clamps_and_preserves_pitch_at_a_new_rate() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let edit = |args: &[&str]| run(dir, &[&["-p", "song.ffp"], args].concat());
    edit(&["patch", "new", "sine"]);
    edit(&["block", "add", "sine", "osc"]);
    edit(&["block", "set", "sine", "osc1.wave", "sine"]);
    edit(&["cable", "add", "sine", "osc1.out", "out.in"]);
    edit(&["track", "add", "Solo", "--patch", "sine"]);
    edit(&["track", "volume", "t1", "6"]);
    for _ in 0..4 {
        edit(&["note", "add", "t1", "A4", "0", "1"]);
    }
    // Exercise PCM clipping with the master limiter deliberately bypassed.
    edit(&["master", "limiter", "off"]);
    let floats = edit(&["render", "float.wav", "--tail", "0", "--rate", "96000"]);
    assert_eq!(floats["bits"], "32f");
    assert_eq!(floats["clipped_samples"], 0);
    let ints = edit(&[
        "render", "int.wav", "--tail", "0", "--rate", "96000", "--bits", "16",
    ]);
    let mut float = WavReader::open(dir.join("float.wav")).unwrap();
    let mut int = WavReader::open(dir.join("int.wav")).unwrap();
    assert_eq!(int.spec().sample_rate, 96_000);
    assert_eq!(int.spec().bits_per_sample, 16);
    assert_eq!(int.duration(), 48_000);
    let samples: Vec<_> = float
        .samples::<f32>()
        .map(|sample| sample.unwrap())
        .collect();
    let clamped = samples.iter().filter(|x| x.abs() > 1.0).count();
    assert!(clamped > 0);
    assert_eq!(ints["clipped_samples"], clamped);
    assert_eq!(ints["peak_dbfs"], 0.0);
    assert!(
        int.samples::<i16>()
            .any(|sample| sample.unwrap() == i16::MAX)
    );
    let crossings = samples
        .iter()
        .step_by(2)
        .zip(samples.iter().step_by(2).skip(1))
        .filter(|(a, b)| **a <= 0.0 && **b > 0.0)
        .count();
    assert!(
        (219..=221).contains(&crossings),
        "{crossings} crossings in half a second"
    );
}

#[test]
fn installed_binary_lists_and_renders_factory_racks_without_asset_files() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let source = Path::new(env!("CARGO_BIN_EXE_ff"));
    let bin = dir.join(source.file_name().unwrap());
    fs::copy(source, &bin).unwrap();
    run_at(&bin, dir, &["project", "new", "song.ffp"]);
    let edit = |args: &[&str]| run_at(&bin, dir, &[&["-p", "song.ffp"], args].concat());
    let racks = [
        "rack-studio",
        "rack-boom",
        "rack-chip",
        "rack-velvet",
        "rack-punch",
        "rack-dust",
        "rack-metal",
        "rack-glass",
    ];
    let listed = edit(&["kit", "list"]);
    for rack in racks {
        assert!(
            listed["kits"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| { row["name"] == rack && row["origin"] == "factory" }),
            "missing {rack}"
        );
    }
    let voices = edit(&[
        "patch",
        "list",
        "--origin",
        "factory",
        "--search",
        "hit-studio-tom",
    ]);
    assert_eq!(voices["patches"][0]["id"], "factory:hit-studio-tom");
    for rack in racks {
        for note in [45, 50] {
            assert!(
                voices["patches"][0]["kits"]
                    .as_array()
                    .unwrap()
                    .contains(&json!({"kit":rack,"note":note}))
            );
        }
    }

    edit(&["tempo", "set", "120"]);
    edit(&["track", "add", "Drums"]);
    edit(&["master", "limiter", "off"]);
    // Match the two-second audition recipe at 120 BPM: 250 ms steps, 120 ms holds.
    for (step, beat) in ["0", "0.5", "1", "1.5", "2", "2.5", "3", "3.5"]
        .into_iter()
        .enumerate()
    {
        if step % 2 == 0 {
            let drum = if step % 4 == 0 { "36" } else { "38" };
            edit(&["note", "add", "t1", drum, beat, "0.24", "--vel", "100"]);
        }
        edit(&["note", "add", "t1", "42", beat, "0.24", "--vel", "80"]);
    }
    let notes = edit(&["note", "list", "t1"]);
    for rack in racks {
        let id = format!("factory:{rack}");
        edit(&["track", "patch", "t1", &id]);
        let state = edit(&["state"]);
        assert_eq!(state["tracks"][0]["patch"], id);
        assert_eq!(edit(&["note", "list", "t1"]), notes, "{rack}");
        assert_eq!(state["patches"], json!([]));
        assert!(state.get("kits").is_none());
        let measure = || edit(&["measure", "--to", "4", "--tail", "0"]);
        let report = measure();
        assert_eq!(report, measure(), "{rack}");
        assert_eq!(report["duration_s"], 2.0);
        assert_eq!(report["silent"], false);
        assert_eq!(report["clipped_samples"], 0);
        assert_eq!(report["limiter_reduction_db"], 0.0);
        assert!(report["peak_dbfs"].as_f64().unwrap() < 0.0, "{rack}");
        for file in ["first.wav", "second.wav"] {
            let render = edit(&["render", file, "--to", "4", "--tail", "0"]);
            assert_eq!(render["clipped_samples"], 0);
        }
        assert_eq!(
            fs::read(dir.join("first.wav")).unwrap(),
            fs::read(dir.join("second.wav")).unwrap(),
            "{rack}"
        );
    }
}

#[test]
fn replacing_a_factory_snare_with_a_project_sample_changes_only_that_pad_until_undo() {
    let temp = live::dirs();
    let root = temp.path();
    run(&root.join("server"), &["project", "new", "song.ffp"]);
    let _live = live::Live::start(root);
    let edit = |args: &[&str]| json_ok(&live::run(root, &[args, &["--json"]].concat()), args);
    edit(&["open", "../server/song.ffp"]);
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ff-engine/tests/fixtures/tone-mono.wav"
    );
    for args in [
        &["kit", "new", "custom", "--from", "factory:rack-dust"][..],
        &["track", "add", "Drums", "--patch", "custom"],
        &["tempo", "set", "120"],
        &["master", "limiter", "off"],
        &["patch", "new", "sampled-snare"],
        &["block", "add", "sampled-snare", "sampler"],
        &["sample", "set", "sampled-snare", "sampler1", fixture],
        &["cable", "add", "sampled-snare", "sampler1.out", "out.in"],
    ] {
        edit(args);
    }
    let pads = ["36", "37", "38", "39", "42", "45", "46", "50"];
    // Three seconds per hit, with a silent guard before the next one.
    for (index, pad) in pads.iter().enumerate() {
        edit(&["note", "add", "t1", pad, &(index * 6).to_string(), "1"]);
    }
    let notes = edit(&["note", "list", "t1"]);
    let original = edit(&["kit", "show", "custom"]);
    let render = || {
        let report = edit(&[
            "render", "pads.wav", "--to", "48", "--tail", "0", "--rate", "48000",
        ]);
        assert!(report["peak_dbfs"].as_f64().is_some_and(|peak| peak < 0.0));
        WavReader::open(root.join("client/pads.wav"))
            .unwrap()
            .samples::<f32>()
            .map(|sample| sample.expect("valid WAV"))
            .collect::<Vec<_>>()
    };
    let before = render();
    edit(&[
        "kit",
        "pad",
        "set",
        "custom",
        "38",
        "sampled-snare",
        "--pitch",
        "60",
    ]);
    assert_eq!(edit(&["note", "list", "t1"]), notes);
    let after = render();
    let slot = 48_000 * 3 * 2;
    assert_eq!(before.len(), pads.len() * slot);
    assert_eq!(after.len(), before.len());
    for ((a, b), pad) in before
        .chunks_exact(slot)
        .zip(after.chunks_exact(slot))
        .zip(pads)
    {
        for samples in [a, b] {
            assert!(samples.iter().all(|sample| sample.is_finite()));
            assert!(
                samples.iter().any(|sample| sample.abs() > 0.01),
                "silent pad {pad}"
            );
            assert!(
                samples[slot - 48_000..].iter().all(|&sample| sample == 0.0),
                "pad {pad} leaked into the next slot"
            );
        }
        assert_eq!(a == b, pad != "38", "pad {pad}");
    }
    edit(&["undo"]);
    assert_eq!(edit(&["kit", "show", "custom"]), original);
    assert_eq!(edit(&["note", "list", "t1"]), notes);
    assert_eq!(render(), before);
}
