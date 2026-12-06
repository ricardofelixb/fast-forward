//! Read and validate source audio without opening an audio device.

use std::{
    fs,
    path::{Path, PathBuf},
};

use ff_core::{Command, CommandError, Document, Project, Ticks};
use ff_engine::media::{decode, peaks, prepare_for_project, probe, resample};
use hound::{SampleFormat, WavSpec, WavWriter};
use tempfile::tempdir;

const FORMATS: [(&str, &str, u16); 4] = [
    ("tone-mono.wav", "wav", 1),
    ("tone-stereo.flac", "flac", 2),
    ("tone-stereo.mp3", "mp3", 2),
    ("tone-stereo.ogg", "ogg", 2),
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn import(path: &Path, length: Option<Ticks>) -> Command {
    Command::AudioImport {
        file: path.display().to_string(),
        track: None,
        start: None,
        length,
        seconds: None,
        source_stem: None,
    }
}

fn prepare(command: &mut Command, dir: Option<&Path>, tempo: f64) -> Result<(), CommandError> {
    let mut document = Document::new(Project::new("Song"));
    document.execute(Command::TempoSet { bpm: tempo })?;
    prepare_for_project(command, dir, document.project())
}

#[test]
fn import_copies_and_reuses_files_without_overwriting_collisions() {
    let project = tempdir().unwrap();
    let source = tempdir().unwrap();
    let name = "tone-stereo.flac";
    let path = source.path().join(name);
    for (fixture_name, stored) in [
        (name, "audio/tone-stereo.flac"),
        (name, "audio/tone-stereo.flac"),
        ("tone-mono.wav", "audio/tone-stereo-2.flac"),
        ("tone-stereo.ogg", "audio/tone-stereo-3.flac"),
        ("tone-mono.wav", "audio/tone-stereo-2.flac"),
    ] {
        fs::copy(fixture(fixture_name), &path).unwrap();
        let mut command = import(&path, None);
        prepare(&mut command, Some(project.path()), 120.0).unwrap();
        assert!(matches!(command, Command::AudioImport { file, .. } if file == stored));
        assert_eq!(
            fs::read(project.path().join(stored)).unwrap(),
            fs::read(&path).unwrap()
        );
    }
    assert_eq!(
        fs::read_dir(project.path().join("audio")).unwrap().count(),
        3
    );
}

#[test]
fn import_reports_an_audio_copy_error_when_a_file_blocks_the_audio_folder() {
    let project = tempdir().unwrap();
    let blocked = project.path().join("audio");
    fs::write(&blocked, b"keep this file").unwrap();
    let mut command = import(&fixture("tone-mono.wav"), None);
    let error = prepare(&mut command, Some(project.path()), 120.0).unwrap_err();
    assert_eq!(error.code(), "audio_copy_failed");
    assert!(error.message().starts_with("cannot store tone-mono.wav: "));
    assert_eq!(fs::read(blocked).unwrap(), b"keep this file");
}

#[cfg(unix)]
#[test]
fn import_refuses_to_copy_into_an_audio_directory_linked_outside_the_project() {
    let project = tempdir().unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), project.path().join("audio")).unwrap();
    let mut command = import(&fixture("tone-mono.wav"), None);
    let error = prepare(&mut command, Some(project.path()), 120.0).unwrap_err();
    assert_eq!(error.code(), "audio_copy_failed");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn import_references_local_files_and_rounds_default_length_up() {
    let project = tempdir().unwrap();
    fs::create_dir(project.path().join("loops")).unwrap();
    let path = project.path().join("loops/a.wav");
    fs::copy(fixture("tone-mono.wav"), &path).unwrap();
    let explicit = Ticks::try_from(4.0).unwrap();
    for (tempo, length, expected) in [
        (120.0, None, 1.0),
        (100.0, None, 800.0 / 960.0),
        (100.01, None, 801.0 / 960.0),
        (120.0, Some(explicit), 4.0),
    ] {
        let mut command = import(&path, length);
        prepare(&mut command, Some(project.path()), tempo).unwrap();
        assert_eq!(
            command,
            Command::AudioImport {
                file: "loops/a.wav".into(),
                track: None,
                start: None,
                length: Some(Ticks::try_from(expected).unwrap()),
                seconds: Some(0.5),
                source_stem: Some("a".into()),
            }
        );
    }
    assert!(!project.path().join("audio").exists());
}

#[test]
fn import_checks_for_a_saved_project_and_decodable_samples_before_copying() {
    let project = tempdir().unwrap();
    let source = tempdir().unwrap();
    let path = source.path().join("truncated.wav");
    let mut wav = fs::read(fixture("tone-mono.wav")).unwrap();
    wav.truncate(wav.len() - 2);
    fs::write(&path, wav).unwrap();
    assert!(probe(&path).is_ok());
    let mut command = import(&path, None);
    assert_eq!(
        prepare(&mut command, None, 120.0).unwrap_err().code(),
        "project_unsaved"
    );
    assert_eq!(
        prepare(&mut command, Some(project.path()), 120.0)
            .unwrap_err()
            .code(),
        "unreadable_audio"
    );
    assert!(!project.path().join("audio").exists());
}

#[test]
fn stereo_waveform_keeps_the_final_partial_bucket() {
    let pcm = decode(&fixture("tone-stereo.flac")).unwrap();
    let waveform = peaks(&pcm);
    assert_eq!(waveform.per, 256);
    assert_eq!(waveform.rate, pcm.rate);
    assert_eq!(waveform.min_max.len(), pcm.frames.len().div_ceil(256));
    let maximum = waveform.min_max.iter().map(|pair| pair[1]).max().unwrap();
    assert!((62..=65).contains(&maximum), "peak was {maximum}");
}

#[test]
fn probe_reports_native_format_and_duration() {
    for (name, format, channels) in FORMATS {
        let info = probe(&fixture(name)).unwrap();
        assert_eq!(info.format, format, "{name}");
        assert_eq!(info.channels, channels, "{name}");
        assert_eq!(info.rate, 44_100, "{name}");
        assert!((info.seconds - 0.5).abs() < 0.03, "{name}: {info:?}");
        assert_eq!(info.frames, if format == "mp3" { 23_040 } else { 22_050 });
    }
}

#[test]
fn sniffing_takes_precedence_over_the_extension() {
    let directory = tempdir().unwrap();
    for (name, format, _) in FORMATS {
        let path = directory.path().join("disguised.wav");
        fs::copy(fixture(name), &path).unwrap();
        assert_eq!(probe(&path).unwrap().format, format);
    }
}

#[test]
fn probe_reports_file_errors_without_leaking_paths() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("x.wav");
    fs::write(&path, b"not a wave file").unwrap();
    let error = CommandError::from(probe(&path).unwrap_err());
    assert_eq!(error.code(), "unreadable_audio");
    assert!(error.message().starts_with("cannot read x.wav: "));

    let path = directory.path().join("x.aiff");
    fs::write(&path, [1, 37, 255, 42]).unwrap();
    let error = CommandError::from(probe(&path).unwrap_err());
    assert_eq!(error.code(), "unsupported_audio");
    assert_eq!(
        error.message(),
        "x.aiff is not a WAV, FLAC, MP3 or Ogg Vorbis file."
    );
    assert_eq!(error.hint(), "Convert it to WAV or FLAC first.");

    let path = directory.path().join("surround.wav");
    WavWriter::create(
        &path,
        WavSpec {
            channels: 6,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        },
    )
    .unwrap()
    .finalize()
    .unwrap();
    let error = CommandError::from(probe(&path).unwrap_err());
    assert_eq!(error.code(), "unsupported_audio");
    assert_eq!(
        error.message(),
        "surround.wav has 6 channels; Fast Forward reads mono and stereo."
    );

    let path = directory.path().join("missing.wav");
    let error = CommandError::from(probe(&path).unwrap_err());
    assert_eq!(error.code(), "audio_not_found");
    assert_eq!(error.message(), "audio file missing.wav was not found.");
    assert_eq!(error.hint(), "Check the path to the audio file.");
}

#[test]
fn chained_ogg_is_unsupported_for_probe_and_decode() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("chain.ogg");
    let link = fs::read(fixture("tone-stereo.ogg")).unwrap();
    fs::write(&path, link.repeat(2)).unwrap();

    for error in [
        CommandError::from(probe(&path).unwrap_err()),
        CommandError::from(decode(&path).unwrap_err()),
    ] {
        assert_eq!(error.code(), "unsupported_audio");
        assert_eq!(error.message(), "chain.ogg contains chained Ogg streams.");
    }
}

#[test]
fn an_overlong_wave_is_refused_before_decoding_samples() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("long.wav");
    let size = 21_u32 * 60 * 8000 * 2;
    let mut header = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\0\0\0".to_vec();
    header[4..8].copy_from_slice(&(size + 36).to_le_bytes());
    header[40..44].copy_from_slice(&size.to_le_bytes());
    fs::write(&path, header).unwrap();
    let error = CommandError::from(probe(&path).unwrap_err());
    assert_eq!(error.code(), "audio_too_long");
    assert_eq!(
        error.message(),
        "long.wav is 21 minutes long; the limit is 20 minutes."
    );
    assert_eq!(
        CommandError::from(decode(&path).unwrap_err()).code(),
        "audio_too_long"
    );
}

fn rms_db(frames: &[[f32; 2]], channel: usize) -> f64 {
    let energy = frames
        .iter()
        .map(|frame| f64::from(frame[channel]).powi(2))
        .sum::<f64>();
    10.0 * (energy / frames.len() as f64).log10()
}

#[test]
fn decoded_fixtures_have_the_expected_stereo_level() {
    for (name, _, channels) in FORMATS {
        let path = fixture(name);
        let pcm = decode(&path).unwrap();
        assert_eq!(pcm.rate, 44_100, "{name}");
        assert_eq!(
            pcm.frames.len() as u64,
            probe(&path).unwrap().frames,
            "{name}"
        );
        assert!((pcm.seconds() - 0.5).abs() < 0.03, "{name}");
        for channel in 0..2 {
            let db = rms_db(&pcm.frames, channel);
            assert!(
                (db + 6.0 + 10.0 * 2_f64.log10()).abs() < 1.0,
                "{name}: {db} dBFS RMS"
            );
        }
        if channels == 1 {
            assert!(
                pcm.frames
                    .iter()
                    .all(|[left, right]| left.to_bits() == right.to_bits())
            );
        }
    }
}

#[test]
fn integer_wave_scaling_uses_the_valid_sample_bits() {
    let directory = tempdir().unwrap();
    let write = |bits| {
        let path = directory.path().join(format!("tone-{bits}.wav"));
        let mut writer = WavWriter::create(
            &path,
            WavSpec {
                channels: 2,
                sample_rate: 44_100,
                bits_per_sample: bits,
                sample_format: SampleFormat::Int,
            },
        )
        .expect("test WAV can be created");
        for value in [-32_768, 32_767, -16_384, 8192] {
            writer
                .write_sample(value << (bits - 16))
                .expect("test sample fits the declared bit depth");
        }
        writer.finalize().expect("test header can be finalized");
        decode(&path).expect("integer WAV can be decoded")
    };
    let pcm16 = write(16);
    let pcm24 = write(24);
    for (actual, expected) in
        pcm24
            .frames
            .iter()
            .flatten()
            .zip([-1.0, 32767.0 / 32768.0, -0.5, 0.25])
    {
        assert!((actual - expected).abs() < 1e-4);
    }
    for (left, right) in pcm16
        .frames
        .iter()
        .flatten()
        .zip(pcm24.frames.iter().flatten())
    {
        assert!((left - right).abs() < 1e-4);
    }
}

#[test]
fn resampling_preserves_duration_and_level() {
    let pcm = decode(&fixture("tone-stereo.flac")).unwrap();
    let converted = resample(&pcm, 48_000);
    assert_eq!(converted.rate, 48_000);
    assert_eq!(converted.frames.len(), 24_000);
    for channel in 0..2 {
        assert!((rms_db(&pcm.frames, channel) - rms_db(&converted.frames, channel)).abs() < 0.5);
    }
    let native = resample(&pcm, 44_100);
    assert_eq!(native.frames, pcm.frames);
    assert_eq!(native.rate, pcm.rate);
    assert_eq!(resample(&pcm, 48_001).frames.len(), 24_001);
}
