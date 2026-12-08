use ff_core::Project;
use ff_generate::{Audio, Backend};
use hound::WavReader;

use super::{Command, headless, run};
use crate::cli;

#[test]
fn generate_places_a_stereo_wav_on_the_requested_grid() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("song.ffp");
    Project::new("scratch").save(&path).unwrap();
    for (name, args) in [
        ("tempo set", &["125"][..]),
        ("track add", &["Keys", "--audio"][..]),
    ] {
        headless(&path, Command::parse_text(name, args).unwrap(), None).unwrap();
    }
    let matches = cli::build()
        .try_get_matches_from([
            "fast-forward",
            "generate",
            "--model",
            "stable-audio-3-medium",
            "--prompt",
            "keys in D minor",
            "--negative-prompt",
            "drums",
            "--cfg",
            "2",
            "--seed",
            "18446744073709551615",
            "--bars",
            "16",
            "--track",
            "t1",
            "--start",
            "8.5",
        ])
        .unwrap();
    let command = || cli::operation(&matches).unwrap();
    let reply = run(command(), Some(&path), |model, request| {
        assert_eq!(model, "stable-audio-3-medium");
        assert_eq!(request.prompt, "keys in D minor");
        assert_eq!(request.negative_prompt, Some("drums"));
        assert_eq!(request.cfg, Some(2.0));
        assert_eq!(request.seed, u64::MAX);
        assert!((request.seconds - 30.72).abs() < 1e-9);
        Ok(Audio {
            sample_rate: 44_100,
            frames: vec![[0.25, -0.125]; 2],
            backend: Backend::Cpu,
        })
    })
    .unwrap();
    assert_eq!(reply["track"], "t1");
    assert_eq!(reply["clip"], "c1");
    assert_eq!(reply["file"], "audio/generated.wav");
    assert_eq!(reply["backend"], "cpu");
    let mut wav = WavReader::open(root.path().join(reply["file"].as_str().unwrap())).unwrap();
    assert_eq!(wav.spec().sample_rate, 44_100);
    assert_eq!(wav.spec().channels, 2);
    let samples = wav.samples::<f32>().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(samples, [0.25, -0.125, 0.25, -0.125]);
    let saved = Project::load(&path).unwrap();
    let clip = &saved.audio_track("t1").unwrap().clips()[0];
    assert_eq!(clip.start(), 8.5_f64.try_into().unwrap());
    assert_eq!(clip.length(), 64.0_f64.try_into().unwrap());
    let collision = run(command(), Some(&path), |_, _| {
        panic!("overlap should prevent generation")
    });
    assert!(collision.is_err());
}
