//! Drive the headless binary from project creation to a rendered WAV.

use std::{fs, path::Path, process::Command};

use hound::{SampleFormat, WavReader, WavSpec};
use insta_cmd::assert_cmd_snapshot;
use serde_json::Value;
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.current_dir(dir).args(args);
    command
}

fn successful(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = ff(dir, args).output().expect("the test binary can start");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn a_project_round_trips_through_the_cli_and_renders_a_wav() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    successful(dir, &["project", "new", "song.ffp"]);
    let path = dir.join("song.ffp");
    let project: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(project["format_version"], 2);

    assert_cmd_snapshot!(
        "track_added",
        ff(dir, &["-p", "song.ffp", "track", "add", "lead", "--json"])
    );
    successful(dir, &["-p", "song.ffp", "tempo", "set", "100"]);
    for pitch in ["C4", "E4", "G4"] {
        successful(
            dir,
            &[
                "-p", "song.ffp", "note", "add", "t1", pitch, "0.5", "1.5", "--vel", "90",
            ],
        );
    }
    assert_cmd_snapshot!("state", ff(dir, &["-p", "song.ffp", "state"]));
    let state: Value =
        serde_json::from_slice(&successful(dir, &["-p", "song.ffp", "state", "--json"])).unwrap();
    assert_eq!(state["format_version"], 2);
    assert_eq!(state["revision"], 0);
    assert_eq!(state["tempo"], 100.0);
    assert_eq!(state["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(state["tracks"][0]["id"], "t1");
    let clips = state["tracks"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 1);
    let notes = clips[0]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 3);
    for (i, note) in notes.iter().enumerate() {
        assert_eq!(note["id"], format!("n{}", i + 1));
        assert_eq!(note["pitch"], [60, 64, 67][i]);
        assert_eq!(note["start"], 0.5);
        assert_eq!(note["length"], 1.5);
        assert_eq!(note["vel"], 90);
    }

    let listing: Value = serde_json::from_slice(&successful(
        dir,
        &["-p", "song.ffp", "track", "list", "--json"],
    ))
    .unwrap();
    assert_eq!(listing["tracks"][0]["clips"], 1);
    assert_eq!(listing["tracks"][0]["notes"], 3);
    assert_cmd_snapshot!("track_list", ff(dir, &["-p", "song.ffp", "track", "list"]));

    assert_cmd_snapshot!("render", ff(dir, &["-p", "song.ffp", "render", "out.wav"]));
    let mut wav = WavReader::open(dir.join("out.wav")).unwrap();
    assert_eq!(
        wav.spec(),
        WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float
        }
    );
    let note_end = 57_600;
    assert!((note_end..note_end + 24_000).contains(&wav.duration()));
    let peak = wav
        .samples::<f32>()
        .map(|s| s.expect("WAV has 32-bit float samples").abs())
        .fold(0.0, f32::max);
    assert!(peak > 0.0 && peak < 1.0);
    successful(dir, &["-p", "song.ffp", "render", "again.wav"]);
    assert_eq!(
        fs::read(dir.join("out.wav")).unwrap(),
        fs::read(dir.join("again.wav")).unwrap()
    );
    successful(
        dir,
        &["-p", "song.ffp", "render", "tail.wav", "--tail", "1"],
    );
    assert_eq!(
        WavReader::open(dir.join("tail.wav")).unwrap().duration(),
        note_end + 48_000
    );
}

#[test]
fn editing_errors_leave_the_project_unchanged() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let mut no_project = ff(dir, &["state"]);
    no_project.env("XDG_RUNTIME_DIR", ".");
    assert_cmd_snapshot!("no_project", no_project);
    successful(dir, &["project", "new", "song.ffp"]);
    successful(dir, &["-p", "song.ffp", "track", "add", "lead"]);
    let path = dir.join("song.ffp");
    let before = fs::read(&path).unwrap();
    assert_cmd_snapshot!(
        "unknown_track",
        ff(
            dir,
            &["-p", "song.ffp", "note", "add", "t9", "C4", "0", "1"]
        )
    );
    assert_cmd_snapshot!(
        "invalid_pitch",
        ff(
            dir,
            &["-p", "song.ffp", "note", "add", "t1", "H9", "0", "1"]
        )
    );
    assert_cmd_snapshot!(
        "invalid_tempo_json",
        ff(dir, &["-p", "song.ffp", "tempo", "set", "401", "--json"])
    );
    assert_cmd_snapshot!("project_exists", ff(dir, &["project", "new", "song.ffp"]));
    let render_in_place = ff(dir, &["-p", "song.ffp", "render", "./song.ffp"])
        .output()
        .unwrap();
    assert_eq!(render_in_place.status.code(), Some(1));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    fs::metadata(path)
        .expect("the command created the file")
        .permissions()
        .mode()
        & 0o777
}

#[cfg(unix)]
#[test]
fn file_modes_follow_the_umask_for_new_projects_and_wavs() {
    for (mask, expected) in [("0022", 0o644), ("0077", 0o600)] {
        let temp = tempdir().unwrap();
        let dir = temp.path();
        for args in [
            &["project", "new", "song.ffp"][..],
            &["-p", "song.ffp", "render", "out.wav"][..],
        ] {
            let output = Command::new("sh")
                .current_dir(dir)
                // Limit the umask change to the child process.
                .args(["-c", "umask \"$1\"; shift; exec \"$@\"", "sh", mask])
                .arg(env!("CARGO_BIN_EXE_ff"))
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        assert_eq!(
            (mode(&dir.join("song.ffp")), mode(&dir.join("out.wav"))),
            (expected, expected),
            "umask {mask}: project and WAV modes"
        );
    }
}

#[cfg(unix)]
#[test]
fn file_modes_survive_replacing_a_project_or_wav() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let dir = temp.path();
    let project = dir.join("song.ffp");
    let wav = dir.join("out.wav");
    successful(dir, &["project", "new", "song.ffp"]);
    successful(dir, &["-p", "song.ffp", "render", "out.wav"]);
    fs::set_permissions(&project, fs::Permissions::from_mode(0o664)).unwrap();
    fs::set_permissions(&wav, fs::Permissions::from_mode(0o640)).unwrap();
    successful(dir, &["-p", "song.ffp", "track", "add"]);
    successful(dir, &["-p", "song.ffp", "render", "out.wav"]);
    assert_eq!((mode(&project), mode(&wav)), (0o664, 0o640));
}

#[test]
fn an_a4_wav_keeps_the_440_hz_period() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    successful(dir, &["project", "new", "song.ffp"]);
    successful(dir, &["-p", "song.ffp", "track", "add"]);
    successful(
        dir,
        &["-p", "song.ffp", "note", "add", "t1", "A4", "0", "1"],
    );
    let result: Value = serde_json::from_slice(&successful(
        dir,
        &["-p", "song.ffp", "render", "a4.wav", "--json"],
    ))
    .unwrap();
    assert_eq!(result["file"], "a4.wav");
    assert_eq!(result["duration_s"], 0.75);
    let mut wav = WavReader::open(dir.join("a4.wav")).unwrap();
    let window = wav
        .samples::<f32>()
        .step_by(2)
        .skip(9_600)
        .take(12_001)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    // One upward zero crossing per period in the sustained saw.
    let periods = window
        .windows(2)
        .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
        .count();
    let hz = periods * 4;
    assert!((436..=444).contains(&hz), "measured {hz} Hz");
}
