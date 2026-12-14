use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    thread,
    time::Duration,
};

use super::{download_agent, prepare, root, verified_file, write_verified};
use crate::{
    Model, ModelFile, STABLE_AUDIO_3_MEDIUM, models_dir, reset_models_dir, set_models_dir,
};

#[test]
fn model_preparation_uses_the_saved_directory_without_moving_the_cache() {
    const CHILD: &str = "FF_MODELS_DIR_TEST_ROOT";
    // Isolate XDG directories without changing the test runner's environment.
    let Some(dir) = env::var_os(CHILD).map(PathBuf::from) else {
        let temp = tempfile::tempdir().unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "cache::tests::model_preparation_uses_the_saved_directory_without_moving_the_cache",
            ])
            .env(CHILD, temp.path())
            .env("XDG_CONFIG_HOME", temp.path().join("config"))
            .env("XDG_CACHE_HOME", temp.path().join("cache"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        return;
    };
    let cache = dir.join("cache/fast-forward");
    let default = cache.join("models");
    let setting = dir.join("config/fast-forward/models-dir");
    assert_eq!(models_dir().unwrap().path, default);
    assert!(!cache.exists());

    let models = dir.join("models ");
    fs::create_dir(&models).unwrap();
    set_models_dir(&models.join("../models ")).unwrap();
    let models = models.canonicalize().unwrap();
    assert!(models_dir().unwrap().configured);
    assert_eq!(models_dir().unwrap().path, models);
    // No files need downloading, but prepare still chooses and locks the model directory.
    let model = Model {
        files: &[],
        ..STABLE_AUDIO_3_MEDIUM
    };
    let (prepared, _lock) = prepare(&model, &mut |_| panic!("unexpected download")).unwrap();
    assert_eq!(prepared, models.join(model.id).join(model.revision));
    assert_eq!(root().unwrap(), cache);
    assert!(!cache.exists());

    assert!(set_models_dir(&dir.join("missing")).is_err());
    assert!(set_models_dir(&setting).is_err());
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let non_utf8 = dir.join(OsStr::from_bytes(b"models-\xff"));
        fs::create_dir(&non_utf8).unwrap();
        let error = set_models_dir(&non_utf8).unwrap_err();
        assert!(error.to_string().contains("UTF-8"));
    }
    assert_eq!(models_dir().unwrap().path, models);
    set_models_dir(&dir).unwrap();
    assert_eq!(models_dir().unwrap().path, dir.canonicalize().unwrap());

    fs::write(&setting, "not/absolute").unwrap();
    assert!(models_dir().is_err());
    reset_models_dir().unwrap();
    reset_models_dir().unwrap();
    assert_eq!(models_dir().unwrap().path, default);
    assert!(!models_dir().unwrap().configured);
    assert!(!setting.exists());
    assert!(prepared.is_dir());
}

#[test]
fn runtime_reuses_only_a_complete_verified_install() {
    use crate::runtime::{Member, Package, install};
    use sha2::{Digest, Sha256};

    let root = tempfile::tempdir().unwrap();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(3);
    tar.append_data(&mut header, "fixture/lib/libfake.so", b"abc".as_slice())
        .unwrap();
    let archive = tar.into_inner().unwrap().finish().unwrap();
    let hash = format!("{:x}", Sha256::digest(&archive));
    let package = Package {
        url: "unused",
        archive: ModelFile {
            path: "fixture.tgz",
            bytes: archive.len() as u64,
            sha256: hash.leak(),
        },
        members: &[Member("fixture/lib/libfake.so", "libfake.so")],
    };
    let cache = |bytes: &[u8]| {
        install(root.path(), &package, |path| {
            write_verified(path, &package.archive, bytes, |_| {})
        })
    };
    assert!(cache(b"unverified").is_err());
    let installed = cache(&archive).unwrap();
    let lib = installed.join("libfake.so");
    assert_eq!(fs::read(&lib).unwrap(), b"abc");
    assert_eq!(cache(b"offline").unwrap(), installed);
    fs::remove_file(&lib).unwrap();
    assert!(cache(b"offline").is_err());
    assert_eq!(cache(&archive).unwrap(), installed);
    assert_eq!(fs::read(lib).unwrap(), b"abc");
}

const FILE: ModelFile = ModelFile {
    path: "weight.onnx",
    bytes: 3,
    sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
};

#[test]
fn only_complete_verified_bytes_enter_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE.path);
    let marker = path.with_added_extension("verified");
    for bad in [b"ab".as_slice(), b"bad", b"abcd"] {
        assert!(write_verified(&path, &FILE, bad, |_| {}).is_err());
        assert!(!path.exists());
        assert!(!marker.exists());
    }
    let mut bytes = 0;
    write_verified(&path, &FILE, b"abc".as_slice(), |total| bytes = total).unwrap();
    assert_eq!(bytes, 3);
    assert!(marker.is_file());
    assert!(verified_file(&path, &FILE).unwrap());
}

#[test]
fn matching_marker_skips_hashing_until_metadata_or_pin_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE.path);
    write_verified(&path, &FILE, b"abc".as_slice(), |_| {}).unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    let modified = file.metadata().unwrap().modified().unwrap();

    // Preserve size and mtime to distinguish trusting the marker from rehashing.
    file.write_all(b"bad").unwrap();
    file.set_modified(modified).unwrap();
    assert!(verified_file(&path, &FILE).unwrap());
    let other_pin = ModelFile {
        sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ..FILE
    };
    assert!(!verified_file(&path, &other_pin).unwrap());
    file.set_modified(modified + Duration::from_secs(2))
        .unwrap();
    assert!(!verified_file(&path, &FILE).unwrap());
}

#[test]
fn valid_cached_asset_rebuilds_missing_or_invalid_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE.path);
    let marker = path.with_added_extension("verified");
    fs::write(&path, b"abc").unwrap();
    assert!(verified_file(&path, &FILE).unwrap());
    let stamp = fs::read(&marker).unwrap();
    fs::write(&marker, b"truncated").unwrap();
    assert!(verified_file(&path, &FILE).unwrap());
    assert_eq!(fs::read(marker).unwrap(), stamp);
}

#[test]
fn stalled_body_does_not_publish_a_download() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\na")
            .unwrap();
        thread::sleep(Duration::from_secs(1));
        drop(stream.write_all(b"bc"));
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE.path);
    let mut response = download_agent(Duration::from_millis(100))
        .get(&url)
        .config()
        .proxy(None)
        .timeout_recv_response(Some(Duration::from_secs(5)))
        .build()
        .call()
        .unwrap();
    let mut received = 0;
    let result = write_verified(&path, &FILE, response.body_mut().as_reader(), |bytes| {
        received = bytes;
    });
    server.join().unwrap();
    let error = result.unwrap_err().downcast::<io::Error>().unwrap();
    assert!(matches!(
        error
            .into_inner()
            .unwrap()
            .downcast::<ureq::Error>()
            .unwrap()
            .as_ref(),
        ureq::Error::Timeout(_)
    ));
    assert_eq!(received, 1);
    assert!(!path.exists());
}
