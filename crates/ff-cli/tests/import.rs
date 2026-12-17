//! Exercise standalone Live conversion through the installed-like executable.
#![forbid(unsafe_code)]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use tempfile::tempdir;

#[path = "support/home.rs"]
mod home;

const BIN: &str = env!("CARGO_BIN_EXE_fast-forward");

fn live_set(tracks: &str) -> String {
    format!(
        r#"<Ableton MinorVersion="11.0"><LiveSet><Tracks>{tracks}</Tracks><MasterTrack Id="0"/></LiveSet></Ableton>"#
    )
}

fn json_file(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("fixture manifest was written"))
        .expect("manifest is JSON")
}

#[test]
fn import_uses_embedded_modules_and_its_own_binary_away_from_checkout() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let bin = root.join("installed bin/fast-forward");
    fs::create_dir(bin.parent().unwrap()).unwrap();
    fs::copy(BIN, &bin).unwrap();
    let wrong_bin = root.join("wrong bin");
    fs::create_dir(&wrong_bin).unwrap();
    let wrong = wrong_bin.join("fast-forward");
    fs::write(&wrong, "#!/bin/sh\nexit 42\n").unwrap();
    fs::set_permissions(&wrong, fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(wrong_bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for dir in [root.to_path_buf(), root.join("wrong modules")] {
        fs::create_dir_all(&dir).unwrap();
        for name in ["als2ffp_automation.py", "json.py"] {
            fs::write(dir.join(name), "raise RuntimeError('wrong module')\n").unwrap();
        }
    }
    fs::create_dir(root.join("Live Project")).unwrap();
    let set = root.join("Live Project/My Set.als");
    let source = live_set(
        r#"
<MidiTrack Id="42"><DeviceChain><DeviceChain><Devices><AuPluginDevice Id="5">
  <ParameterList><PluginFloatParameter Id="41"><ParameterName Value="Tone"/>
    <ParameterValue><Manual Value="0"/><AutomationTarget Id="41"/></ParameterValue>
  </PluginFloatParameter></ParameterList>
</AuPluginDevice></Devices></DeviceChain></DeviceChain>
<AutomationEnvelopes><Envelopes><AutomationEnvelope Id="0">
  <EnvelopeTarget><PointeeId Value="41"/></EnvelopeTarget>
  <Automation><Events><FloatEvent Time="0" Value="0"/><FloatEvent Time="4" Value="1"/></Events></Automation>
</AutomationEnvelope></Envelopes></AutomationEnvelopes></MidiTrack>"#,
    );
    fs::write(&set, &source).unwrap();
    fs::write(root.join("my patches.json"), r#"{"42":"init"}"#).unwrap();
    fs::write(
        root.join("my automation.json"),
        r#"[{"source_track_id":"42","source_device_id":"5","source_parameter_name":"Tone",
             "target":"filter1.cutoff","interpolation":"linear","calibration":[[0,100],[1,6400]]}]"#,
    ).unwrap();
    let run = |args: &[&str]| {
        home::command_in_home(&bin, root)
            .env("PATH", &path)
            .env("PYTHONPATH", root.join("wrong modules"))
            .env("FAST_FORWARD", &wrong)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&[
        "import",
        "ableton",
        "Live Project/My Set.als",
        "--out",
        "new projects",
        "--patch-map",
        "my patches.json",
        "--automation-map",
        "my automation.json",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{output:?}\n{}",
        fs::read_to_string(root.join("new projects/My Set.manifest.json")).unwrap_or_default()
    );
    assert_eq!(output.stderr.as_slice(), b"");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["project"], "new projects/My Set.ffp");
    assert_eq!(reply["manifest"], "new projects/My Set.manifest.json");
    assert_eq!(reply["loss"]["silent_instruments"], 0);
    let state = run(&["-p", "new projects/My Set.ffp", "state", "--json"]);
    assert!(state.status.success(), "{state:?}");
    let state: Value = serde_json::from_slice(&state.stdout).unwrap();
    assert_eq!(state["tracks"][0]["patch"], "init");
    let report = json_file(&root.join("new projects/My Set.manifest.json"));
    assert_eq!(report["status"], "converted");
    assert_eq!(report["tracks"][0]["source_track_id"], "42");
    assert_eq!(report["automation"]["counts"]["mapped_envelopes"], 1);
    assert_eq!(reply["loss"]["approximate_automation_lanes"], 1);
    assert_eq!(fs::read_to_string(set).unwrap(), source);
}

#[test]
fn import_reports_partial_fidelity_in_text_and_json() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let tracks = r#"
<MidiTrack Id="9"><DeviceChain><DeviceChain><Devices>
  <StereoGain Id="3"><Mono><Manual Value="true"/><AutomationTarget Id="81"/></Mono></StereoGain>
  <Eq8 Id="4"><GlobalGain><Manual Value="-3"/></GlobalGain></Eq8>
</Devices></DeviceChain></DeviceChain><AutomationEnvelopes><Envelopes><AutomationEnvelope Id="0">
  <EnvelopeTarget><PointeeId Value="81"/></EnvelopeTarget>
  <Automation><Events><BoolEvent Time="0" Value="true"/></Events></Automation>
</AutomationEnvelope></Envelopes></AutomationEnvelopes></MidiTrack>
<AudioTrack Id="18"><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
  <AudioClip Id="33"><CurrentStart Value="0"/><CurrentEnd Value="2"/>
    <SampleRef><FileRef><RelativePath Value="not here.wav"/></FileRef></SampleRef>
  </AudioClip>
  <AudioClip Id="34"><CurrentStart Value="2"/><CurrentEnd Value="4"/>
    <SampleRef><FileRef><RelativePath Value="ambiguous.wav"/></FileRef></SampleRef>
  </AudioClip>
</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>"#;
    fs::write(root.join("draft.als"), live_set(tracks)).unwrap();
    for dir in [
        "explicit project",
        "media one",
        "media two",
        "fixture tools",
    ] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    for dir in ["media one", "media two"] {
        fs::write(root.join(dir).join("ambiguous.wav"), b"mock audio").unwrap();
    }
    // At the process boundary, supply duration metadata without requiring ffmpeg in Rust CI.
    let probe = root.join("fixture tools/ffprobe");
    fs::write(
        &probe,
        "#!/bin/sh\nprintf '%s\\n' '{\"streams\":[{\"duration\":\"1\"}]}'\n",
    )
    .unwrap();
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(root.join("fixture tools"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |name: &str, extra: &[&str]| {
        home::command_in_home(BIN, root)
            .env("PATH", &path)
            .args([
                "import",
                "ableton",
                "draft.als",
                "--out",
                "output",
                "--name",
                name,
                "--project-dir",
                "explicit project",
                "--search-dir",
                "media one",
                "--search-dir",
                "media two",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let output = run("Plain reply", &[]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("output/Plain reply.ffp"));
    assert!(text.contains("output/Plain reply.manifest.json"));
    assert!(text.contains("1 missing, 1 ambiguous"));
    assert!(text.contains("1 silent"));
    assert!(!text.contains("ambiguous.wav"));
    let output = run("JSON reply", &["--json"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr.as_slice(), b"");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    for key in [
        "missing_media",
        "ambiguous_media",
        "silent_instruments",
        "unmapped_envelopes",
        "unsupported_mix_effects",
    ] {
        assert_eq!(reply["loss"][key], 1, "{key}: {reply}");
    }
    assert_eq!(reply["loss"]["approximate_mix_effects"], 3);
    let report = json_file(&root.join("output/JSON reply.manifest.json"));
    assert_eq!(report["tracks"][1]["track_id"], "t2");
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["source_track_id"] == "18"
                && row["source_clip_id"] == "34"
                && row["category"] == "ambiguous")
    );
}

#[test]
fn overlapping_import_cannot_claim_either_output() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for dir in ["original", "other", "fixture tools"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let tracks = r#"
<AudioTrack Id="42"><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
  <AudioClip Id="1"><CurrentStart Value="0"/><CurrentEnd Value="2"/>
    <SampleRef><FileRef><RelativePath Value="source.wav"/></FileRef></SampleRef>
  </AudioClip>
</Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>"#;
    fs::write(root.join("original/demo.als"), live_set(tracks)).unwrap();
    fs::write(root.join("original/source.wav"), "mock audio").unwrap();
    fs::write(
        root.join("other/demo.als"),
        live_set("").replace("11.0", "12.0"),
    )
    .unwrap();

    let probe = root.join("fixture tools/ffprobe");
    // Pause after the importer checked the outputs. A failed probe simulates unusable media.
    fs::write(&probe, "#!/bin/sh\n: > probe-started\nwhile [ -e probe-started ] && [ ! -e probe-release ]; do sleep 0.01; done\nexit 1\n").unwrap();
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(root.join("fixture tools"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let import = |set: &str, out: &str| {
        let mut command = home::command_in_home(BIN, root);
        command
            .env("PATH", &path)
            .args(["import", "ableton", set, "--out", out, "--json"]);
        command
    };
    let first = import("original/demo.als", "converted")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("probe-started").exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let reached_probe = root.join("probe-started").exists();
    let second = reached_probe.then(|| import("other/demo.als", "./converted").output());
    let project = root.join("converted/demo.ffp");
    let manifest = root.join("converted/demo.manifest.json");
    let claimed = (project.exists(), manifest.exists());
    fs::write(root.join("probe-release"), "").unwrap();
    let first = first.wait_with_output().unwrap();
    assert!(
        reached_probe,
        "first conversion never reached the probe: {first:?}"
    );
    let second = second.unwrap().unwrap();
    assert_eq!(
        claimed,
        (false, false),
        "overlapping conversion claimed an output: {second:?}"
    );
    assert!(!second.status.success(), "{second:?}");
    assert!(
        String::from_utf8(second.stderr)
            .unwrap()
            .contains("another import")
    );
    assert!(first.status.success(), "{first:?}");
    assert!(project.is_file());
    let report = json_file(&manifest);
    assert_eq!(report["status"], "converted");
    assert_eq!(report["tracks"][0]["source_track_id"], "42");
    assert_eq!(fs::read_dir(root.join("converted")).unwrap().count(), 2);
}

#[test]
fn import_rejects_project_mode_and_existing_outputs_and_keeps_failure_manifest() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("demo.als"), live_set("")).unwrap();
    let run = |before: &[&str], after: &[&str]| {
        home::command_in_home(BIN, root)
            .args(before)
            .args(["import", "ableton", "demo.als", "--out", "converted"])
            .args(after)
            .output()
            .unwrap()
    };
    let output = run(&["-p", "song.ffp"], &[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("omit -p")
    );
    assert!(!root.join("converted").exists());
    let dir = root.join("converted");
    fs::create_dir(&dir).unwrap();
    symlink("not created", dir.join("demo.manifest.json")).unwrap();
    let output = run(&[], &["--json"]);
    assert!(!output.status.success());
    assert_eq!(output.stdout.as_slice(), b"");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already exists")
    );
    assert_eq!(
        fs::read_link(dir.join("demo.manifest.json")).unwrap(),
        Path::new("not created")
    );
    assert!(!dir.join("demo.ffp").exists());
    fs::write(dir.join("taken.ffp"), "previous edits").unwrap();
    let output = run(&[], &["--name", "taken"]);
    assert!(!output.status.success());
    assert_eq!(
        fs::read_to_string(dir.join("taken.ffp")).unwrap(),
        "previous edits"
    );
    assert!(!dir.join("taken.manifest.json").exists());

    fs::write(root.join("demo.als"), live_set("").replace("11.0", "12.0")).unwrap();
    let output = run(&[], &["--name", "Bad Set", "--json"]);
    assert!(!output.status.success());
    assert_eq!(output.stdout.as_slice(), b"");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "ableton_import_failed");
    assert_eq!(
        error["error"]["details"]["manifest"],
        "converted/Bad Set.manifest.json"
    );
    assert!(
        !String::from_utf8(output.stderr)
            .unwrap()
            .contains("als2ffp:")
    );
    assert!(!dir.join("Bad Set.ffp").exists());
    let report = json_file(&dir.join("Bad Set.manifest.json"));
    assert_eq!(report["status"], "failed");
    assert_eq!(report["issues"][0]["detail"], "expected a Live 11 set");

    let output = home::command_in_home(BIN, root)
        .env("PATH", root)
        .args(["import", "ableton", "demo.als", "--out", "missing python"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout.as_slice(), b"");
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("install Python 3.10")
    );
    assert!(
        fs::read_dir(root.join("missing python"))
            .unwrap()
            .next()
            .is_none()
    );
}
