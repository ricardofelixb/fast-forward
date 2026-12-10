use std::{
    io,
    time::{Duration, Instant},
};

use ff_kontrol::{
    models::Model,
    screen::{self, Frame},
};

use super::Device;
use crate::{SessionHandle, Status};

const REFRESH: Duration = Duration::from_millis(100);
const MESSAGE_DURATION: Duration = Duration::from_secs(1);

pub(super) struct Display {
    frame: Frame,
    next: Instant,
    message: Option<(Frame, Instant)>,
}

impl Display {
    pub(super) fn start(
        session: &SessionHandle,
        status: &Status,
        model: Model,
        device: &mut dyn Device,
    ) -> io::Result<Self> {
        let frame = page(session, status);
        write(device, model, &frame)?;
        Ok(Self {
            frame,
            next: Instant::now() + REFRESH,
            message: None,
        })
    }

    pub(super) fn deadline(&self) -> Instant {
        self.next
    }

    pub(super) fn show_message(&mut self, lines: &[&str]) {
        self.message = Some((screen::message(lines), Instant::now() + MESSAGE_DURATION));
    }

    pub(super) fn update(
        &mut self,
        session: &SessionHandle,
        status: &Status,
        model: Model,
        device: &mut dyn Device,
    ) -> io::Result<()> {
        let frame = match &self.message {
            Some((frame, until)) if Instant::now() < *until => frame.clone(),
            _ => {
                self.message = None;
                page(session, status)
            }
        };
        // Each status sample can produce at most one frame. This also caps writes at 10 Hz.
        if frame != self.frame {
            write(device, model, &frame)?;
            self.frame = frame;
        }
        self.next = Instant::now() + REFRESH;
        Ok(())
    }
}

fn page(session: &SessionHandle, status: &Status) -> Frame {
    let project = session.snapshot();
    let title = status
        .armed
        .as_deref()
        .and_then(|id| project.track(id).ok())
        .map_or("", ff_core::Track::name);
    let mut frame = screen::page(title, 1, 1, &std::array::from_fn(|_| None));
    frame.text(0, 7, "No knobs", 1);
    frame
}

pub(super) fn write(device: &mut dyn Device, model: Model, frame: &Frame) -> io::Result<()> {
    for report in screen::reports(model, frame) {
        device.write_report(&report)?;
    }
    Ok(())
}
