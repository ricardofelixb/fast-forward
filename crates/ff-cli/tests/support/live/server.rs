//! Start a CLI server, wait for readiness, and reap it even on test failure.

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub(crate) struct Live(pub(crate) Child);

impl Live {
    pub(crate) fn spawn(mut command: Command, runtime_dir: &Path) -> Self {
        let mut live = Self(
            command
                .stdout(Stdio::piped())
                .spawn()
                .expect("serve starts"),
        );
        let stdout = live.0.stdout.take().expect("serve pipes readiness");
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _sent = send.send(BufReader::new(stdout).lines().next());
        });
        let listening = receive
            .recv_timeout(Duration::from_secs(5))
            .expect("serve announces readiness")
            .expect("serve produced a line")
            .expect("read serve readiness");
        assert_eq!(
            listening,
            format!(
                "listening {}",
                runtime_dir.join("fast-forward/ff.sock").display()
            )
        );
        live
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}
