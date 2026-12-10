use std::{
    io,
    time::{Duration, Instant},
};

use ff_kontrol::{
    models::Model,
    screen::{self, Frame},
};

use super::{Device, note_tracks, selected_track};
use crate::session::Snapshot;

const REFRESH: Duration = Duration::from_millis(100);
const MESSAGE_DURATION: Duration = Duration::from_secs(1);
const TRACK_DURATION: Duration = Duration::from_secs(5);
const TRACK_ROWS: usize = 4;

pub(super) struct Display {
    frame: Frame,
    next: Instant,
    message: Option<(Frame, Instant)>,
    tracks_until: Option<Instant>,
}

impl Display {
    pub(super) fn start(
        view: &Snapshot,
        model: Model,
        device: &mut dyn Device,
    ) -> io::Result<Self> {
        let frame = page(view);
        write(device, model, &frame)?;
        Ok(Self {
            frame,
            next: Instant::now() + REFRESH,
            message: None,
            tracks_until: None,
        })
    }

    pub(super) fn deadline(&self) -> Instant {
        self.next
    }

    pub(super) fn show_message(&mut self, lines: &[&str]) {
        self.message = Some((screen::message(lines), Instant::now() + MESSAGE_DURATION));
    }

    pub(super) fn toggle_track_view(&mut self, now: Instant) {
        self.message = None;
        self.tracks_until = (!self.track_view_active(now)).then_some(now + TRACK_DURATION);
    }

    pub(super) fn track_activity(&mut self, now: Instant) {
        if self.track_view_active(now) {
            self.tracks_until = Some(now + TRACK_DURATION);
        }
    }

    pub(super) fn hide_track_view(&mut self) {
        self.tracks_until = None;
    }

    pub(super) fn clear_overlays(&mut self) {
        self.hide_track_view();
        self.message = None;
    }

    pub(super) fn showing_tracks(&self, now: Instant) -> bool {
        self.track_view_active(now) && self.message.as_ref().is_none_or(|(_, until)| now >= *until)
    }

    fn track_view_active(&self, now: Instant) -> bool {
        self.tracks_until.is_some_and(|until| now < until)
    }

    pub(super) fn update(
        &mut self,
        view: &Snapshot,
        now: Instant,
        knobs_midi: bool,
        model: Model,
        device: &mut dyn Device,
    ) -> io::Result<()> {
        let frame = match &self.message {
            Some((frame, until)) if now < *until => frame.clone(),
            _ => {
                self.message = None;
                if self.track_view_active(now) {
                    track_view(view)
                } else if knobs_midi {
                    screen::message(&["Knobs send MIDI"])
                } else {
                    page(view)
                }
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

fn page(view: &Snapshot) -> Frame {
    let title = selected_track(view).map_or("", ff_core::Track::name);
    let mut frame = screen::page(title, 1, 1, &std::array::from_fn(|_| None));
    frame.text(0, 7, "No knobs", 1);
    frame
}

fn track_view(view: &Snapshot) -> Frame {
    let tracks: Vec<_> = note_tracks(&view.project).collect();
    let selected = tracks
        .iter()
        .position(|track| Some(track.id()) == view.status.armed.as_deref());
    let start = selected
        .unwrap_or_default()
        .saturating_sub(1)
        .min(tracks.len().saturating_sub(TRACK_ROWS));
    let lines: Vec<_> = tracks
        .iter()
        .enumerate()
        .skip(start)
        .take(TRACK_ROWS)
        .map(|(index, track)| {
            let marker = if selected == Some(index) { '>' } else { ' ' };
            let muted = if track.muted() { 'M' } else { ' ' };
            let soloed = if track.soloed() { 'S' } else { ' ' };
            format!("{marker}{muted}{soloed} {}", track.name())
        })
        .collect();
    let lines: Vec<_> = lines.iter().map(String::as_str).collect();
    screen::message(&lines)
}

pub(super) fn write(device: &mut dyn Device, model: Model, frame: &Frame) -> io::Result<()> {
    for report in screen::reports(model, frame) {
        device.write_report(&report)?;
    }
    Ok(())
}
