use std::fs;

use super::{verified_file, write_verified};
use crate::ModelFile;

const FILE: ModelFile = ModelFile {
    path: "weight.onnx",
    bytes: 3,
    sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
};

#[test]
fn only_complete_verified_bytes_enter_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE.path);
    for bad in [b"ab".as_slice(), b"bad", b"abcd"] {
        assert!(write_verified(&path, &FILE, bad, |_| {}).is_err());
        assert!(!path.exists());
    }
    let mut bytes = 0;
    write_verified(&path, &FILE, b"abc".as_slice(), |total| bytes = total).unwrap();
    assert_eq!(bytes, 3);
    assert!(verified_file(&path, &FILE).unwrap());
    fs::write(&path, b"bad").unwrap();
    assert!(!verified_file(&path, &FILE).unwrap());
}
