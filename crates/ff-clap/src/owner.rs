use std::{
    io,
    sync::{Mutex, PoisonError, mpsc},
    thread::{self, JoinHandle},
};

use crate::{Catalog, Descriptor};

static OWNER: Mutex<Owner> = Mutex::new(Owner::Idle);

type List = mpsc::Sender<Vec<Descriptor>>;

enum Owner {
    Idle,
    Running(mpsc::Sender<List>, JoinHandle<()>),
    Closed,
}

/// Lists the installed instrument descriptors on the process's CLAP owner.
/// The first call scans trusted search roots and keeps their catalog until shutdown.
///
/// # Errors
/// Returns an error if the owner cannot start or has stopped.
pub fn installed_instruments() -> io::Result<Vec<Descriptor>> {
    let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*owner, Owner::Idle) {
        let (send, receive) = mpsc::channel::<List>();
        let worker = thread::Builder::new()
            .name("ff-clap".into())
            .spawn(move || {
                let catalog = Catalog::installed();
                for reply in receive {
                    let _sent = reply.send(catalog.instruments().cloned().collect());
                }
            })?;
        *owner = Owner::Running(send, worker);
    }
    let Owner::Running(send, _) = &*owner else {
        return Err(closed());
    };
    let (reply, result) = mpsc::channel();
    send.send(reply).map_err(|_disconnected| closed())?;
    drop(owner);
    result.recv().map_err(|_disconnected| closed())
}

fn closed() -> io::Error {
    io::Error::other("the CLAP owner has stopped")
}

/// Stops the process's CLAP owner, dropping native entries on that thread.
pub fn shutdown() {
    let mut state = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Owner::Running(send, worker) = std::mem::replace(&mut *state, Owner::Closed) {
        drop(state);
        drop(send);
        drop(worker.join());
    }
}
