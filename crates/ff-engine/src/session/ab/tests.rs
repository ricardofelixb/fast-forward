use std::{
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use ff_core::Command;

use super::super::{Session, cpal_input, plugin_fixture};

// Installed only in the isolated fixture process. Hold a completed measurement
// just before delivery, including when its revision becomes obsolete.
static PAUSE: OnceLock<mpsc::Sender<mpsc::Sender<()>>> = OnceLock::new();

pub(super) fn pause_measurement() {
    if let Some(started) = PAUSE.get() {
        let (release, wait) = mpsc::channel();
        if started.send(release).is_ok() {
            let _released = wait.recv_timeout(Duration::from_secs(15));
        }
    }
}

#[test]
fn blocked_match_allows_switches_and_coalesces_edits() {
    if !plugin_fixture::in_fixture(
        "session::ab::tests::blocked_match_allows_switches_and_coalesces_edits",
    ) {
        return;
    }
    let timeout = Duration::from_secs(3);
    let (started, measurements) = mpsc::channel();
    PAUSE.set(started).unwrap();
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugin-track.ffp");
    let session = Session::start_with_input(Some(file), false, cpal_input()).unwrap();
    let (done, replies) = mpsc::channel();
    let (proceed, blocked) = mpsc::channel();
    let client = session.clone();
    let controls = thread::spawn(move || {
        let run = |name, args: &[&str]| {
            client
                .execute(Command::parse_text(name, args).unwrap().into())
                .result
                .unwrap()
        };
        run("loop set", &["0", "2"]);
        run("loop on", &[]);
        run("ab start", &["Levels"]);
        run("track volume", &["t1", "-3"]);
        run("play", &[]);
        run("ab match", &["on"]);
        blocked.recv_timeout(timeout).unwrap();
        assert!(client.status().transport.playing);
        assert_eq!(run("ab switch", &["a"])["match_gain_db"], 0.0);
        let revision = client.status().revision;
        ff_clap::fixture_edit_gain(1, 64, true);
        let deadline = Instant::now() + timeout;
        while client.status().revision == revision && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(run("ab status", &[])["side"], "b");
        for volume in ["-4", "-5", "-6"] {
            run("track volume", &["t1", volume]);
        }
        run("stop", &[]);
        done.send(()).unwrap();
    });
    let obsolete = measurements.recv_timeout(timeout).unwrap();
    proceed.send(()).unwrap();
    replies
        .recv_timeout(timeout)
        .expect("session waited for Match");
    controls.join().unwrap();
    assert!(
        measurements.try_recv().is_err(),
        "only one render at a time"
    );
    obsolete.send(()).unwrap();
    let latest = measurements.recv_timeout(timeout).unwrap();
    let gain = || session.status().ab.unwrap().match_gain_db.unwrap();
    assert_eq!(gain(), 0.0, "obsolete result reached playback");
    latest.send(()).unwrap();
    let deadline = Instant::now() + timeout;
    while gain() == 0.0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(gain(), 12.0, "include both the CLAP edit and final fader");
    session.shutdown_and_wait();
}
