//! The socket accepts independent clients while the owner serializes edits.
#![forbid(unsafe_code)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    thread,
};

use ff_core::Project;
use ff_engine::{Session, audio::AudioOptions, ipc::Server};
use serde_json::{Value, json};

fn exchange(stream: &mut BufReader<UnixStream>, request: &str) -> Value {
    writeln!(stream.get_mut(), "{request}").expect("request is writable");
    let mut reply = String::new();
    stream.read_line(&mut reply).expect("server replies");
    serde_json::from_str(&reply).expect("reply is JSON")
}

fn connect(socket: &Path) -> BufReader<UnixStream> {
    BufReader::new(UnixStream::connect(socket).expect("server is listening"))
}

#[test]
fn comparison_guards_are_shared_by_clients_and_discard_preserves_history() {
    let runtime = tempfile::tempdir().unwrap();
    let file = runtime.path().join("song.ffp");
    let socket = runtime.path().join("ff.sock");
    fs::set_permissions(runtime.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let server = Server::bind(&socket).unwrap();
    let serving = thread::spawn(move || server.run(&session));
    let mut agent = connect(&socket);
    let mut listener = connect(&socket);
    let save = json!({"cmd":"save", "args":{"file":file}}).to_string();
    let open = json!({"cmd":"open", "args":{"file":file}}).to_string();
    assert_eq!(exchange(&mut agent, r#"{"cmd":"track add"}"#)["ok"], true);
    assert_eq!(exchange(&mut agent, &save)["ok"], true);
    let original = fs::read(&file).unwrap();
    let start = r#"{"cmd":"ab start","args":{"title":"Review"}}"#;
    assert_eq!(exchange(&mut agent, start)["ok"], true);
    let status = exchange(&mut listener, r#"{"cmd":"status"}"#);
    assert_eq!(
        status["result"]["ab"],
        json!({"title":"Review","side":"b","loudness_match":false,"match_gain_db":null})
    );
    assert_eq!(status["result"]["dirty"], true);
    for (request, code) in [
        (&*save, "ab_open"),
        (&*open, "unsaved_changes"),
        (r#"{"cmd":"quit"}"#, "unsaved_changes"),
    ] {
        let reply = exchange(&mut listener, request);
        assert_eq!(reply["error"]["code"], code);
        assert!(reply["error"]["hint"].as_str().unwrap().contains("ab keep"));
    }
    assert_eq!(exchange(&mut agent, r#"{"cmd":"track add"}"#)["ok"], true);
    assert_eq!(
        exchange(&mut listener, r#"{"cmd":"ab discard"}"#)["ok"],
        true
    );
    let status = exchange(&mut agent, r#"{"cmd":"status"}"#);
    assert_eq!(status["result"]["ab"], Value::Null);
    assert_eq!(status["result"]["dirty"], false);
    assert_eq!(status["result"]["undo_depth"], 1);
    assert_eq!(exchange(&mut agent, r#"{"cmd":"undo"}"#)["ok"], true);
    assert_eq!(
        exchange(&mut agent, r#"{"cmd":"track list"}"#)["result"]["tracks"],
        json!([])
    );
    assert_eq!(exchange(&mut agent, start)["ok"], true);
    let discard_open = json!({"cmd":"open", "args":{"file":file,"discard":true}});
    assert_eq!(
        exchange(&mut listener, &discard_open.to_string())["ok"],
        true
    );
    assert_eq!(
        exchange(&mut agent, r#"{"cmd":"status"}"#)["result"]["ab"],
        Value::Null
    );
    assert_eq!(fs::read(file).unwrap(), original);
    assert_eq!(exchange(&mut agent, start)["ok"], true);
    assert_eq!(
        exchange(&mut listener, r#"{"cmd":"quit","args":{"force":true}}"#)["ok"],
        true
    );
    serving.join().unwrap().unwrap();
}

#[test]
fn stale_socket_permissions_and_clients_share_one_ordered_project() {
    let runtime = tempfile::tempdir().unwrap();
    let dir = runtime.path().join("fast-forward");
    let socket = dir.join("ff.sock");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    drop(UnixListener::bind(&socket).unwrap());
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let server = Server::bind(&socket).unwrap();
    let serving = thread::spawn(move || server.run(&session));
    for (path, mode) in [(&dir, 0o700), (&socket, 0o600)] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    assert_eq!(
        Server::bind(&socket).unwrap_err().to_string(),
        format!(
            "Fast Forward is already running (pid {}).",
            std::process::id()
        )
    );
    let mut disconnected = UnixStream::connect(&socket).unwrap();
    disconnected.write_all(br#"{"cmd":"track add"}"#).unwrap();
    drop(disconnected);
    let mut client = connect(&socket);
    assert_eq!(exchange(&mut client, "not json")["ok"], false);
    assert_eq!(
        exchange(&mut client, r#"{"cmd":"status"}"#)["result"]["revision"],
        0
    );
    thread::scope(|scope| {
        for _ in 0..4 {
            let socket = &socket;
            scope.spawn(move || {
                let mut client = connect(socket);
                for _ in 0..50 {
                    assert_eq!(exchange(&mut client, r#"{"cmd":"track add"}"#)["ok"], true);
                }
            });
        }
    });
    let state = exchange(&mut client, r#"{"cmd":"state"}"#);
    assert_eq!(state["revision"], 200);
    assert_eq!(state["result"]["tracks"].as_array().unwrap().len(), 200);
    let project_file = runtime.path().join("song.ffp");
    let save = json!({"cmd":"save", "args":{"file":project_file}});
    assert_eq!(exchange(&mut client, &save.to_string())["ok"], true);
    assert_eq!(Project::load(&project_file).unwrap().tracks().len(), 200);
    let result = exchange(
        &mut client,
        &json!({"cmd":"batch", "args":{"commands":[
            {"cmd":"note add", "args":{"track":"t1","pitch":"C4","start":0,"length":1}},
            {"cmd":"note add", "args":{"track":"t1","pitch":"E4","start":0,"length":1}}
        ]}})
        .to_string(),
    );
    assert_eq!(result["revision"], 201);
    assert_eq!(result["result"]["applied"], 2);
    assert_eq!(
        exchange(&mut client, r#"{"cmd":"measure"}"#)["result"]["scope"],
        "mix"
    );
    let wav = runtime.path().join("mix.wav");
    let render = json!({"cmd":"render", "args":{"file":wav}});
    assert_eq!(exchange(&mut client, &render.to_string())["ok"], true);
    assert_eq!(&fs::read(wav).unwrap()[..4], b"RIFF");
    assert_eq!(exchange(&mut client, r#"{"cmd":"undo"}"#)["ok"], true);
    assert_eq!(
        exchange(&mut client, r#"{"cmd":"note list","args":{"track":"t1"}}"#)["result"],
        json!({"notes":[]})
    );
    assert_eq!(
        exchange(&mut client, r#"{"cmd":"quit","args":{"force":true}}"#)["ok"],
        true
    );
    serving.join().unwrap().unwrap();
    assert!(!socket.exists());
}
