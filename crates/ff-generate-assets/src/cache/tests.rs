use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use super::{download_agent, verified_file, write_verified};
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
