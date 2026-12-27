//! Discover and inspect cutoff automation in saved projects.

use std::{path::Path, process::Command};

use ff_core::BlockParamType::{Choice, Modulation, Sample};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::tempdir;

fn run(dir: &Path, args: &str) -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["-p", "song.ffp"])
        .args(args.split_whitespace())
        .output()
        .expect("ff starts");
    assert!(
        out.status.success(),
        "{args}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn query(dir: &Path, args: &str) -> Value {
    serde_json::from_slice(&run(dir, &format!("{args} --json"))).expect("ff writes JSON")
}

fn setup(dir: &Path) {
    for args in [
        "project new song.ffp",
        "track patch t1 pad",
        "track volume t1 -6",
        "automation set t1 volume 0 -12",
    ] {
        run(dir, args);
    }
}

#[test]
fn discovery_shows_base_values_and_filters_in_block_order() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    assert_eq!(
        &query(dir, "automation targets t1")["targets"]
            .as_array()
            .unwrap()[..2],
        json!([
            {"target": "volume", "unit": "dB", "min": -60.0, "max": 6.0,
             "scale": "linear", "base": -6.0, "stepped": false, "automated": true},
            {"target": "filter1.cutoff", "unit": "Hz", "min": 20.0, "max": 20000.0,
             "scale": "exponential", "base": 1100.0, "stepped": false, "automated": false}
        ])
        .as_array()
        .unwrap()
    );
    assert_eq!(
        query(dir, "automation targets t2"),
        json!({
            "track": "t2", "targets": [
                {"target": "volume", "unit": "dB", "min": -60.0, "max": 6.0,
                 "scale": "linear", "base": 0.0, "stepped": false, "automated": false},
                {"target": "pan", "unit": "", "min": -1.0, "max": 1.0,
                 "scale": "linear", "base": 0.0, "stepped": false, "automated": false}
            ]
        })
    );
    run(dir, "patch new mypad --from pad");
    run(dir, "block add mypad filter --id earlier");
    run(dir, "track patch t1 mypad");
    let targets = query(dir, "automation targets t1");
    let cutoffs: Vec<_> = targets["targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|target| target["target"].as_str().unwrap().ends_with(".cutoff"))
        .collect();
    assert_eq!(cutoffs.len(), 2);
    assert_eq!(cutoffs[0]["target"], "filter1.cutoff");
    assert_eq!(cutoffs[1]["target"], "earlier.cutoff");
    assert_eq!(cutoffs[1]["base"], 2000.0);
    assert!(
        String::from_utf8(run(dir, "automation targets t1"))
            .unwrap()
            .contains("earlier.cutoff")
    );
}

#[test]
fn hold_is_only_available_on_native_synth_note_tracks() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    for args in [
        "track add audio --audio",
        "kit new probe-kit",
        "track add kit --patch probe-kit",
        "return add Echo",
        "automation set t1 hold 0 1",
        "track patch t1 probe-kit",
    ] {
        run(dir, args);
    }
    for owner in ["t1", "t2", "t3", "t4", "r1", "master"] {
        let targets = query(dir, &format!("automation targets {owner} --all"));
        assert!(
            targets["targets"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["target"] != "hold"),
            "hold must not resolve on {owner}"
        );
        let output = Command::new(env!("CARGO_BIN_EXE_ff"))
            .current_dir(dir)
            .args([
                "-p",
                "song.ffp",
                "automation",
                "set",
                owner,
                "hold",
                "1",
                "0",
                "--json",
            ])
            .output()
            .expect("ff starts");
        assert!(
            !output.status.success(),
            "hold unexpectedly accepted on {owner}"
        );
    }
    let listed = query(dir, "automation list t1 --target hold");
    assert_eq!(listed["tracks"][0]["lanes"][0]["status"], "unresolved");
    run(dir, "track patch t1 pad");
    let listed = query(dir, "automation list t1 --target hold --at 1");
    assert_eq!(listed["tracks"][0]["lanes"][0]["value"], 1.0);
}

#[test]
fn native_effect_controls_are_reachable_on_each_bus() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    run(dir, "return add Echo");
    for (owner, command) in [
        ("r1", "return effect add r1"),
        ("master", "master effect add"),
    ] {
        for spec in ff_core::block_catalog()
            .iter()
            .filter(|spec| spec.scope != "voice")
        {
            run(dir, &format!("{command} {} --id probe", spec.name));
            let targets = query(dir, &format!("automation targets {owner}"));
            for param in spec.params {
                let target = format!("probe.{}", param.name);
                let exposed = targets["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["target"] == target);
                if (spec.name, param.name) == ("reverb", "size") {
                    assert!(!exposed, "room size allocates delay lines");
                    continue;
                }
                assert!(exposed, "missing {owner} {target}");
                let value = param.ty.default_value().unwrap();
                run(dir, &format!("automation set {owner} {target} 0 {value}"));
                run(dir, &format!("automation clear {owner} {target}"));
            }
            let remove = if owner == "master" {
                "master effect remove"
            } else {
                "return effect remove r1"
            };
            run(dir, &format!("{remove} probe"));
        }
    }
}

#[test]
fn editable_patch_controls_have_lanes_or_specific_reasons() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    run(dir, "patch new audit --from init");
    run(dir, "track patch t1 audit");
    for spec in ff_core::block_catalog()
        .iter()
        .filter(|spec| spec.scope == "voice")
    {
        run(dir, &format!("block add audit {} --id probe", spec.name));
        let targets = query(dir, "automation targets t1 --all");
        for param in spec.params {
            let target = format!("probe.{}", param.name);
            let row = targets["targets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["target"] == target)
                .unwrap_or_else(|| panic!("missing {target}"));
            let structural = matches!(
                (spec.name, param.name, param.ty),
                ("osc", "unison" | "spread", _)
                    | (_, _, Choice { .. } | Sample { .. } | Modulation)
            );
            assert_eq!(row["reason"].is_string(), structural, "{row}");
            if !structural {
                let value = param.ty.default_value().unwrap();
                run(dir, &format!("block set audit {target} {value}"));
                run(dir, &format!("automation set t1 {target} 0 {value}"));
                run(dir, &format!("automation clear t1 {target}"));
            }
        }
        run(dir, "block remove audit probe");
    }
    run(dir, "track insert add t1 eq");
    run(dir, "track insert add t1 compressor");
    run(dir, "track insert eq t1 i1 2 --q 4");
    run(dir, "track insert compressor t1 i2 --makeup-db 6");
    let targets = query(dir, "automation targets t1");
    for (target, base) in [
        ("i1.band2.q", 4),
        ("i2.makeup", 6),
        ("i2.threshold", -18),
        ("i2.attack", 10),
        ("i2.release", 100),
        ("i2.ratio", 4),
    ] {
        let row = targets["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["target"] == target)
            .unwrap_or_else(|| panic!("missing {target}"));
        assert_eq!(row["base"].as_f64(), Some(f64::from(base)));
        run(dir, &format!("automation set t1 {target} 0 {base}"));
    }
    run(dir, "automation set t1 osc1.octave 0 0");
    run(dir, "automation set t1 osc1.octave 8 1");
    let lanes = query(dir, "automation list t1 --at 4 --target osc1.octave");
    assert_eq!(lanes["tracks"][0]["lanes"][0]["value"], 1.0);
}

#[test]
fn mixer_lanes_survive_disk_edits_and_read_back_at_a_beat() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    run(dir, "return add Echo");
    for (owner, target, start, end) in [
        ("t1", "pan", "-1", "1"),
        ("r1", "volume", "-18", "-6"),
        ("r1", "pan", "-1", "1"),
        ("master", "volume", "-18", "-6"),
        ("master", "limiter.gain", "0", "12"),
    ] {
        run(dir, &format!("automation set {owner} {target} 0 {start}"));
        run(dir, &format!("automation set {owner} {target} 8 {end}"));
        let lane = |beat| {
            query(
                dir,
                &format!("automation list {owner} --target {target} --at {beat}"),
            )["tracks"][0]["lanes"][0]
                .clone()
        };
        let midpoint = f64::midpoint(start.parse().unwrap(), end.parse().unwrap());
        assert_eq!(lane(4)["value"], midpoint);
        run(dir, &format!("automation move {owner} {target} 8 --to 4"));
        assert_eq!(lane(4)["value"], end.parse::<f64>().unwrap());
        run(dir, &format!("automation enable {owner} {target} off"));
        assert_eq!(lane(4)["status"], "off");
        run(dir, &format!("automation remove {owner} {target} 0"));
        run(dir, &format!("automation clear {owner} {target}"));
        assert!(lane(4).is_null());
    }
}

#[test]
fn cutoff_list_reports_exponential_values_or_unresolved_status() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    for args in [
        "automation set t1 filter1.cutoff 0 200",
        "automation set t1 filter1.cutoff 32 8000",
    ] {
        run(dir, args);
    }
    let list = |args| query(dir, args)["tracks"][0]["lanes"][1].clone();
    let active = list("automation list t1 --at 16");
    assert_eq!(active["target"], "filter1.cutoff");
    assert_eq!(active["status"], "active");
    assert_eq!(active["scale"], "exponential");
    assert_eq!(active["unit"], "Hz");
    assert_eq!(active["base"], 1100.0);
    let midpoint = (200.0_f64 * 8000.0).sqrt();
    assert!((active["value"].as_f64().unwrap() / midpoint - 1.0).abs() < 1e-9);
    run(dir, "automation enable t1 filter1.cutoff off");
    assert_eq!(
        query(dir, "automation targets t1")["targets"][1]["automated"],
        true
    );
    run(dir, "patch new empty");
    run(dir, "track patch t1 empty");
    for args in ["automation list t1 --at 16", "automation list t1"] {
        let unresolved = list(args);
        assert_eq!(
            unresolved,
            json!({"target": "filter1.cutoff", "enabled": false,
            "status": "unresolved", "unit": null, "min": null, "max": null,
            "scale": null, "base": null, "value": null, "points": active["points"]})
        );
    }
    assert!(
        String::from_utf8(run(dir, "automation list t1 --at 16"))
            .unwrap()
            .contains("filter1.cutoff unresolved")
    );
    run(dir, "track patch t1 pad");
    assert_eq!(list("automation list t1")["status"], "off");
}

#[test]
fn send_discovery_and_list_follow_return_removal() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    setup(dir);
    run(dir, "return add verb");
    assert_eq!(
        query(dir, "automation targets t1")["targets"][2],
        json!({"target": "send.r1", "unit": "dB", "min": -60.0, "max": 6.0,
               "scale": "linear", "base": -60.0, "stepped": false, "automated": false})
    );
    run(dir, "automation set t1 send.r1 0 -60");
    run(dir, "automation set t1 send.r1 8 0");
    run(dir, "send set t1 r1 -12");
    let lane = || {
        query(dir, "automation list t1 --target send.r1 --at 4")["tracks"][0]["lanes"][0].clone()
    };
    let active = lane();
    assert_eq!(active["value"], -30.0);
    assert_eq!(active["base"], -12.0);
    assert_cmd_snapshot!(
        "send_list_at",
        Command::new(env!("CARGO_BIN_EXE_ff"))
            .current_dir(dir)
            .args([
                "-p",
                "song.ffp",
                "automation",
                "list",
                "t1",
                "--target",
                "send.r1",
                "--at",
                "4"
            ])
    );
    run(dir, "return remove r1");
    let missing = lane();
    assert_eq!(missing["status"], "unresolved");
    assert_eq!(missing["points"], active["points"]);
}

#[test]
fn measure_return_hears_the_automated_send_rise() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    for args in [
        "project new song.ffp",
        "note add t1 C4 0 8",
        "return add verb --effect drive",
        "return effect set r1 drive1.amount 0",
        "automation set t1 send.r1 0 -60",
        "automation set t1 send.r1 8 0",
    ] {
        run(dir, args);
    }
    let early = query(dir, "measure --return r1 --from 0 --to 1");
    let late = query(dir, "measure --return r1 --from 7 --to 8");
    let rise = late["peak_dbfs"].as_f64().unwrap() - early["peak_dbfs"].as_f64().unwrap();
    assert!(rise > 40.0, "return peak rose by only {rise} dB");
}

#[test]
fn discovery_is_registered_as_a_query() {
    let temp = tempdir().unwrap();
    let command = query(temp.path(), "commands")["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "automation targets")
        .unwrap()
        .clone();
    assert_eq!(command["kind"], "query");
    assert_eq!(
        command["example"],
        "fast-forward automation targets t1 --all"
    );
}
