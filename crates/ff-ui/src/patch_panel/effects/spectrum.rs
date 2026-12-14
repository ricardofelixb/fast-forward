use std::{sync::mpsc, thread};

use egui::{Context, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2};
use ff_core::{Command, Insert, InsertEffect, Project, Ticks};
use ff_dsp::{LiveSpectrum, SpectrumReading};
use ff_engine::{SessionHandle, query::SpectrumReport};

use crate::{
    Palette,
    live_meters::{REPAINT_INTERVAL, dbfs},
    patch_panel::{Frame, graphs::fraction},
};

#[derive(Debug, Default)]
pub(super) struct Spectrum {
    target: Option<Target>,
    generation: u64,
    queued: Option<Command>,
    pending: Option<Pending>,
    reading: Option<SpectrumReading>,
    analyzer: Option<LiveSpectrum>,
    live: Option<SpectrumReading>,
    last_poll: Option<f64>,
}

#[derive(Debug)]
struct Target {
    project: u64,
    track: String,
    insert: Insert,
}

#[derive(Debug)]
struct Pending {
    generation: u64,
    result: mpsc::Receiver<Option<SpectrumReading>>,
}

impl Spectrum {
    pub(super) fn hide(&mut self, handle: &SessionHandle) {
        if self.target.take().is_some() {
            handle.watch_eq(None);
            self.generation += 1;
            self.queued = None;
            self.reading = None;
            self.live = None;
            self.last_poll = None;
        }
    }

    pub(super) fn update(
        &mut self,
        ctx: &Context,
        project: &Project,
        track: &str,
        insert: Option<&Insert>,
        frame: &Frame<'_>,
    ) {
        let Some(insert) =
            insert.filter(|insert| matches!(insert.effect(), InsertEffect::Eq { .. }))
        else {
            self.hide(frame.handle);
            return;
        };
        let same_track = self.target.as_ref().is_some_and(|target| {
            (target.project, target.track.as_str()) == (frame.generation, track)
        });
        let same_watch = same_track
            && self
                .target
                .as_ref()
                .is_some_and(|target| target.insert.id() == insert.id());
        if !same_watch {
            self.hide(frame.handle);
            frame.handle.watch_eq(Some((track, insert.id())));
        }
        self.poll_live(ctx, track, insert.id(), frame);
        if !same_watch
            || self
                .target
                .as_ref()
                .is_some_and(|target| &target.insert != insert)
        {
            self.generation += 1;
            self.target = Some(Target {
                project: frame.generation,
                track: track.into(),
                insert: insert.clone(),
            });
            self.queued = request(project, track, frame.status.transport.position);
            if self.queued.is_none() {
                self.reading = None;
            }
        }

        if let Some(pending) = &self.pending {
            let result = pending.result.try_recv();
            if matches!(result, Err(mpsc::TryRecvError::Empty)) {
                return;
            }
            if pending.generation == self.generation {
                self.reading = result.ok().flatten();
            }
            self.pending = None;
        }
        // Only one offline render at a time; bursts of edits replace the queued request.
        let Some(command) = self.queued.take() else {
            return;
        };
        let (send, result) = mpsc::channel();
        let handle = frame.handle.clone();
        let project_generation = frame.generation;
        let repaint = ctx.clone();
        let worker = thread::Builder::new()
            .name("track spectrum".into())
            .spawn(move || {
                let reply = handle.execute_in_generation(command.into(), project_generation);
                let reading = reply
                    .result
                    .ok()
                    .and_then(|value| serde_json::from_value::<SpectrumReport>(value).ok())
                    .map(|report| report.reading);
                if send.send(reading).is_ok() {
                    repaint.request_repaint();
                }
            });
        if worker.is_ok() {
            self.pending = Some(Pending {
                generation: self.generation,
                result,
            });
        } else {
            self.reading = None;
        }
    }

    fn poll_live(&mut self, ctx: &Context, track: &str, insert: &str, frame: &Frame<'_>) {
        // The peak reading gates the FFT, including when the last tap window was left
        // intact by a stopped callback. The graph itself still has an offline source.
        if frame
            .meters
            .stage_level(track, insert)
            .into_iter()
            .all(|peak| dbfs(peak) <= -72.0)
        {
            self.live = None;
            self.last_poll = None;
            return;
        }
        let now = ctx.input(|input| input.time);
        let elapsed = self
            .last_poll
            .map_or(REPAINT_INTERVAL.as_secs_f64(), |last| now - last);
        if elapsed < REPAINT_INTERVAL.as_secs_f64() {
            return;
        }
        self.last_poll = Some(now);
        let mut reading = frame
            .handle
            .live_eq_spectrum_into(self.analyzer.get_or_insert_with(LiveSpectrum::default))
            .filter(|reading| !reading.silent);
        if let (Some(next), Some(previous)) = (&mut reading, &self.live) {
            for (band, old) in next.bands.iter_mut().zip(&previous.bands) {
                if let Some(old) = old.level_db {
                    let fall = old - 48.0 * elapsed;
                    if fall > band.level_db.unwrap_or(-72.0) {
                        band.level_db = Some(fall);
                    }
                }
            }
        }
        self.live = reading;
    }

    pub(super) fn draw(
        &self,
        ui: &Ui,
        graph: &Response,
        plot: Rect,
        palette: &Palette,
        insert: &str,
        frequency: impl Fn(f64) -> f64,
    ) {
        let live = self.live.as_ref().filter(|_| {
            self.target
                .as_ref()
                .is_some_and(|target| target.insert.id() == insert)
        });
        let Some(reading) = live.or(self.reading.as_ref()) else {
            return;
        };
        let label = if live.is_some() {
            "Live EQ spectrum"
        } else {
            "Track spectrum"
        };
        if live.is_some() && ui.is_rect_visible(plot) {
            ui.ctx().request_repaint_after(REPAINT_INTERVAL);
        }
        let response = ui.interact(plot, graph.id.with("spectrum"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, response.enabled(), label));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            let strongest = reading
                .bands
                .iter()
                .filter_map(|band| band.level_db.map(|level| (band.hz, level)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let detail = strongest.map_or_else(
                || "silent".into(),
                |(hz, level)| format!("strongest: {hz} Hz at {level:.1} dBFS"),
            );
            node.set_value(format!("{} bands; {detail}", reading.bands.len()));
        });
        let x = |hz| plot.left() + plot.width() * fraction(frequency(hz));
        let color = palette.dark_foreground.gamma_multiply(0.45);
        for band in &reading.bands {
            let Some(level) = band.level_db else {
                continue;
            };
            let height = plot.height() * fraction((level + 72.0) / 72.0);
            let (left, right) = (x(band.low_hz) + 0.5, x(band.high_hz) - 0.5);
            if right > left && height > 0.0 {
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        pos2(left, plot.bottom() - height),
                        pos2(right, plot.bottom()),
                    ),
                    0,
                    color,
                );
            }
        }
    }
}

fn request(project: &Project, track: &str, position: f64) -> Option<Command> {
    let region = project.loop_region();
    let (from, to) = if region.enabled() {
        (region.start(), region.end())
    } else {
        let end = project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .map(ff_core::Clip::end)
            .max()?;
        let from = Ticks::try_from(position.max(0.0)).ok()?;
        let to = if end.beats() <= position + 64.0 {
            end
        } else {
            Ticks::try_from(position + 64.0).ok()?
        };
        (from, to)
    };
    (from < to).then(|| Command::Spectrum {
        track: Some(track.into()),
        pad: None,
        ret: None,
        from: Some(from),
        to: Some(to),
        tail: Some(0.0),
    })
}
