use std::{
    fs::{File, TryLockError},
    io::{self, ErrorKind, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixDatagram},
    path::Path,
};

use super::ControllerState;

/// A pollable HID connection that keeps each report in a separate read or write.
pub trait Device: AsRawFd + Send {
    /// Read one report. Zero bytes indicates disconnection.
    ///
    /// # Errors
    /// Returns an I/O error if the report could not be read.
    fn read_report(&mut self, report: &mut [u8]) -> io::Result<usize>;

    /// Write one complete report.
    ///
    /// # Errors
    /// Returns an I/O error if the full report could not be written.
    fn write_report(&mut self, report: &[u8]) -> io::Result<()>;
}

impl Device for File {
    fn read_report(&mut self, report: &mut [u8]) -> io::Result<usize> {
        self.read(report)
    }

    fn write_report(&mut self, report: &[u8]) -> io::Result<()> {
        complete(self.write(report)?, report.len())
    }
}

impl Device for UnixDatagram {
    fn read_report(&mut self, report: &mut [u8]) -> io::Result<usize> {
        self.recv(report)
    }

    fn write_report(&mut self, report: &[u8]) -> io::Result<()> {
        complete(self.send(report)?, report.len())
    }
}

fn complete(written: usize, length: usize) -> io::Result<()> {
    if written == length {
        Ok(())
    } else {
        Err(io::Error::new(
            ErrorKind::WriteZero,
            "incomplete HID report",
        ))
    }
}

pub(super) fn open(node: &Path) -> Result<File, ControllerState> {
    let file = File::options()
        .read(true)
        .write(true)
        .open(node)
        .map_err(|error| classify(error.kind()))?;
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => ControllerState::Busy,
        TryLockError::Error(error) => classify(error.kind()),
    })?;
    Ok(file)
}

fn classify(kind: ErrorKind) -> ControllerState {
    if kind == ErrorKind::PermissionDenied {
        ControllerState::NoAccess
    } else {
        ControllerState::Absent
    }
}
