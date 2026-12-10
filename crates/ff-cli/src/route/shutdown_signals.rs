use std::thread;

use anyhow::{Context, Result};
use async_signal::{Signal, Signals};
use futures_lite::{StreamExt, future};

pub(super) struct ShutdownSignals(Signals);

impl ShutdownSignals {
    // Register before the keyboard enters host mode and stay registered through its drop.
    pub(super) fn register() -> Result<Self> {
        Ok(Self(
            Signals::new([Signal::Int, Signal::Term]).context("register shutdown signals")?,
        ))
    }

    pub(super) fn watch(
        &mut self,
        stop: impl FnOnce() + Send,
        run: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        thread::scope(|scope| {
            let (done, finished) = async_channel::bounded::<()>(1);
            let watcher = thread::Builder::new()
                .name("ff-shutdown-signals".into())
                .spawn_scoped(scope, move || {
                    future::block_on(future::race(
                        async {
                            let signal = self.0.next().await;
                            stop();
                            signal
                                .transpose()
                                .map(|_| ())
                                .context("read shutdown signal")
                        },
                        async {
                            // A normal quit or startup error also needs to release the watcher.
                            let _ = finished.recv().await;
                            Ok(())
                        },
                    ))
                })
                .context("start shutdown signal watcher")?;
            let result = run();
            drop(done);
            let watched = watcher
                .join()
                .expect("shutdown signal watcher does not panic");
            result.and(watched)
        })
    }
}
