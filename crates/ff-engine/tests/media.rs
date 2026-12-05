//! Read and validate source audio without opening an audio device.

use std::{
    fs,
    path::{Path, PathBuf},
};

use ff_core::CommandError;
use ff_engine::media::probe;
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
    assert_eq!(error.code(), "patch_file");
    assert!(error.message().starts_with("cannot import missing.wav: "));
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
}
