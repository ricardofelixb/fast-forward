use std::{mem, sync::Arc};

use ff_clap::BlockTime;
use ff_core::{
    BlockKind, CommandError, ControlOwner, DetectorSource, Insert, InsertEffect, Lane, Project,
    Track,
};

use crate::{
    Compressor, CompressorSettings,
    automation::{
        AutomationFrame, BlockLanes, EqLane, ParamLane, eq_values, native_lanes, prepare_eq_lanes,
        prepare_params, song_block_end,
    },
    clap_effect::{ClapSlot, PrepareEffect},
    compressor::automated_settings,
    effects::Stereo,
    eq::{EqBand, EqError, EqSettings, Equalizer, frequency_ceiling},
    eq_tap::EqTapRecorder,
    meter::{Peak, StageId},
};

#[derive(Debug, Default)]
pub(crate) struct InsertChain(Box<[Slot]>);

#[derive(Debug)]
struct Slot {
    id: u64,
    stage_id: StageId,
    bypassed: bool,
    peak: Peak,
    processor: Processor,
}

#[derive(Debug)]
enum Processor {
    Compressor {
        dsp: Compressor,
        base: CompressorSettings,
        lanes: BlockLanes,
        detector: Detector,
    },
    Eq(Box<EqProcessor>),
    Clap(Box<ClapSlot>),
    Unavailable,
}

#[derive(Debug)]
struct EqProcessor {
    settings: EqSettings,
    lanes: Box<[EqLane]>,
    last_update: Option<AutomationFrame>,
    // Only new EQs allocate a history ring. A prepared edit for an existing EQ
    // takes ownership of the running processor when the callback installs it.
    dsp: Option<Box<Equalizer>>,
}

#[derive(Debug)]
enum Detector {
    Internal,
    External(usize),
}

/// A new chain and its stable-ID mapping into the previous chain.
#[derive(Debug)]
pub(crate) struct InsertEdit {
    chain: InsertChain,
    previous: Box<[Option<usize>]>,
}

impl InsertEdit {
    pub(crate) fn prepare_live(
        &mut self,
        track: &Track,
        rate: u32,
        prepare: &mut PrepareEffect<'_>,
    ) {
        self.chain.prepare_live(track, rate, prepare);
    }
}

/// Project validation guarantees that a track insert has a numeric i-prefixed ID.
pub(crate) fn insert_number(insert: &Insert) -> u64 {
    insert
        .id()
        .strip_prefix('i')
        .and_then(|id| id.parse().ok())
        .expect("validated insert ID")
}

pub(crate) fn same_clap_assignment(a: &Insert, b: &Insert) -> bool {
    match (a.effect(), b.effect()) {
        (InsertEffect::Clap(a), InsertEffect::Clap(b)) => a.same_assignment(b),
        _ => false,
    }
}

pub(crate) fn compressor_lanes<'a>(
    track: &'a Track,
    id: &str,
) -> impl Iterator<Item = (&'static str, &'a Lane)> {
    native_lanes(ControlOwner::Track(track), id, BlockKind::Compressor)
}

impl InsertChain {
    pub(crate) fn compile(project: &Project, track: &Track, rate: u32) -> Self {
        Self(
            track
                .inserts()
                .iter()
                .map(|insert| Slot::compile(project, track, insert, rate, false))
                .collect(),
        )
    }

    pub(crate) fn prepare(project: &Project, track: &Track, old: &Track, rate: u32) -> InsertEdit {
        let previous: Box<[_]> = track
            .inserts()
            .iter()
            .map(|insert| old.inserts().iter().position(|old| old.id() == insert.id()))
            .collect();
        let chain = Self(
            track
                .inserts()
                .iter()
                .zip(&previous)
                .map(|(insert, &index)| {
                    let reuse_eq = index.is_some_and(|index| {
                        matches!(old.inserts()[index].effect(), InsertEffect::Eq { .. })
                    });
                    Slot::compile(project, track, insert, rate, reuse_eq)
                })
                .collect(),
        );
        InsertEdit { chain, previous }
    }

    pub(crate) fn prepare_live(
        &mut self,
        track: &Track,
        rate: u32,
        prepare: &mut PrepareEffect<'_>,
    ) {
        for (slot, insert) in self.0.iter_mut().zip(track.inserts()) {
            if let (Processor::Clap(clap), InsertEffect::Clap(sound)) =
                (&mut slot.processor, insert.effect())
            {
                prepare(insert.id(), sound, &mut || clap.prepare_live(rate));
            }
        }
    }

    pub(crate) fn replace(&mut self, edit: &mut InsertEdit) {
        for (slot, &index) in edit.chain.0.iter_mut().zip(&edit.previous) {
            if let Some(previous) = index.and_then(|index| self.0.get_mut(index)) {
                slot.processor.carry_state(&mut previous.processor);
                mem::swap(&mut slot.peak, &mut previous.peak);
                if slot.bypassed != previous.bypassed
                    && let Processor::Clap(clap) = &mut slot.processor
                {
                    clap.reset_params();
                }
            }
        }
        mem::swap(self, &mut edit.chain);
    }

    pub(crate) fn replace_params(&mut self, id: u64, lanes: &mut Option<Arc<[ParamLane]>>) {
        if let Some(slot) = self.0.iter_mut().find(|slot| slot.id == id)
            && let Processor::Clap(clap) = &mut slot.processor
        {
            clap.replace_params(lanes);
        }
    }

    pub(crate) fn replace_eq_lanes(&mut self, id: u64, lanes: &mut Box<[EqLane]>) {
        if let Some(slot) = self.0.iter_mut().find(|slot| slot.id == id)
            && let Processor::Eq(eq) = &mut slot.processor
        {
            mem::swap(&mut eq.lanes, lanes);
            eq.last_update = None;
        }
    }

    pub(crate) fn replace_compressor_lanes(&mut self, id: u64, lanes: &mut BlockLanes) {
        if let Some(slot) = self.0.iter_mut().find(|slot| slot.id == id)
            && let Processor::Compressor { lanes: current, .. } = &mut slot.processor
        {
            mem::swap(current, lanes);
        }
    }

    pub(crate) fn reset_automation(&mut self) {
        for slot in &mut self.0 {
            match &mut slot.processor {
                Processor::Clap(clap) => clap.reset_params(),
                Processor::Eq(eq) => eq.last_update = None,
                _ => {}
            }
        }
    }

    pub(crate) fn detectors(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().filter_map(|slot| match slot {
            Slot {
                bypassed: false,
                processor:
                    Processor::Compressor {
                        detector: Detector::External(index),
                        ..
                    },
                ..
            } => Some(*index),
            _ => None,
        })
    }

    pub(crate) fn remap_detectors(&mut self, slots: &[Option<usize>]) {
        for slot in &mut self.0 {
            if !slot.bypassed
                && let Processor::Compressor {
                    detector: Detector::External(index),
                    ..
                } = &mut slot.processor
            {
                *index = slots[*index].expect("scoped render includes active detector sources");
            }
        }
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        for slot in &mut self.0 {
            if let Processor::Clap(clap) = &mut slot.processor {
                clap.prepare_offline(rate)?;
            }
        }
        Ok(())
    }

    pub(crate) fn pending(&self) -> bool {
        self.0.iter().any(|slot| {
            !slot.bypassed && matches!(&slot.processor, Processor::Clap(clap) if clap.pending())
        })
    }

    pub(crate) fn unprepared(&self) -> Option<CommandError> {
        self.0.iter().find_map(|slot| match &slot.processor {
            Processor::Clap(clap) => clap.unprepared(),
            _ => None,
        })
    }

    pub(crate) fn process(
        &mut self,
        mut frame: Stereo,
        sources: &[Stereo],
        time: BlockTime,
        automation: AutomationFrame,
        metered: bool,
        mut eq_tap: Option<&mut EqTapRecorder>,
    ) -> Result<Stereo, CommandError> {
        for slot in &mut self.0 {
            if !slot.bypassed {
                frame = slot.processor.process(frame, sources, time, automation)?;
            } else if let Processor::Clap(clap) = &mut slot.processor {
                clap.advance_bypassed(time);
            }
            if metered {
                slot.peak.add(frame);
            }
            if let Some(tap) = eq_tap.as_deref_mut()
                && matches!(slot.processor, Processor::Eq(_))
                && tap.matches_insert(slot.id)
            {
                tap.push(frame);
            }
        }
        Ok(frame)
    }

    pub(crate) fn stage_meters(
        &mut self,
    ) -> impl Iterator<Item = (StageId, &mut Peak, Option<f32>)> {
        self.0.iter_mut().map(|slot| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "compressor meter reduction uses f32"
            )]
            let reduction = match &slot.processor {
                Processor::Compressor { dsp, .. } => Some(if slot.bypassed {
                    0.0
                } else {
                    dsp.reduction_db() as f32
                }),
                Processor::Eq(_) | Processor::Clap(_) | Processor::Unavailable => None,
            };
            (slot.stage_id, &mut slot.peak, reduction)
        })
    }
}

impl Slot {
    fn compile(
        project: &Project,
        track: &Track,
        insert: &Insert,
        rate: u32,
        reuse_eq: bool,
    ) -> Self {
        Self {
            id: insert_number(insert),
            stage_id: StageId::from_id(insert.id()),
            bypassed: insert.bypassed(),
            peak: Peak::default(),
            processor: Processor::compile(project, track, insert, rate, reuse_eq),
        }
    }
}

impl Processor {
    fn compile(
        project: &Project,
        track: &Track,
        insert: &Insert,
        rate: u32,
        reuse_eq: bool,
    ) -> Self {
        match insert.effect() {
            InsertEffect::Compressor { settings, detector } => {
                let base = CompressorSettings {
                    threshold_db: settings.threshold_db,
                    ratio: settings.ratio,
                    attack_ms: settings.attack_ms,
                    release_ms: settings.release_ms,
                    makeup_db: settings.makeup_db,
                };
                Self::Compressor {
                    dsp: Compressor::new(base, rate),
                    base,
                    lanes: BlockLanes::prepare(compressor_lanes(track, insert.id())),
                    detector: match detector {
                        DetectorSource::Internal => Detector::Internal,
                        DetectorSource::Track(id) => Detector::External(
                            project
                                .tracks()
                                .iter()
                                .position(|track| track.id() == id)
                                .expect("validated detector refers to an existing track"),
                        ),
                    },
                }
            }
            InsertEffect::Eq { bands } => {
                let bands = bands.map(|band| {
                    let mut band = EqBand::from(band);
                    // Preserve the saved frequency when a device has a low Nyquist limit.
                    band.frequency_hz = band.frequency_hz.min(frequency_ceiling(f64::from(rate)));
                    band
                });
                let settings = match EqSettings::new(rate, bands) {
                    Err(EqError::SampleRate) => return Self::Unavailable,
                    settings => settings.expect("validated project bands fit the DSP bounds"),
                };
                Self::Eq(Box::new(EqProcessor {
                    settings,
                    lanes: prepare_eq_lanes(track, insert),
                    last_update: None,
                    dsp: (!reuse_eq).then(|| Box::new(Equalizer::new(&settings))),
                }))
            }
            InsertEffect::Clap(sound) => Self::Clap(Box::new(
                ClapSlot::new(format!("{} insert {}", track.id(), insert.id()), sound)
                    .with_params(prepare_params(track, Some(insert.id()))),
            )),
        }
    }

    fn carry_state(&mut self, previous: &mut Self) {
        match (self, previous) {
            (Self::Compressor { dsp, .. }, Self::Compressor { dsp: old, .. }) => {
                dsp.carry_reduction(old);
            }
            (Self::Eq(eq), Self::Eq(old)) => {
                mem::swap(&mut eq.dsp, &mut old.dsp);
                if eq.settings != old.settings {
                    eq.dsp
                        .as_mut()
                        .expect("installed EQ owns its processor")
                        .set_settings(&eq.settings);
                }
            }
            (Self::Clap(clap), Self::Clap(old)) => clap.carry_state(old),
            _ => {}
        }
    }

    fn process(
        &mut self,
        frame: Stereo,
        sources: &[Stereo],
        time: BlockTime,
        automation: AutomationFrame,
    ) -> Result<Stereo, CommandError> {
        Ok(match self {
            Self::Compressor {
                dsp,
                base,
                lanes,
                detector,
            } => {
                let settings = automated_settings(*base, lanes, automation);
                if settings != dsp.settings() {
                    dsp.set_settings(settings);
                }
                let key = match *detector {
                    Detector::Internal => None,
                    Detector::External(index) => Some(sources[index]),
                };
                dsp.process(frame, key)
            }
            Self::Eq(eq) => eq.process(frame, automation),
            Self::Clap(clap) => return clap.process(frame, time, Some(automation)),
            Self::Unavailable => frame,
        })
    }
}

impl EqProcessor {
    fn process(&mut self, frame: Stereo, time: AutomationFrame) -> Stereo {
        let dsp = self.dsp.as_mut().expect("installed EQ owns its processor");
        if self.last_update.is_none_or(|last| {
            !self.lanes.is_empty()
                && (time.project_frame < last.project_frame
                    || time.project_frame >= song_block_end(last.project_frame)
                    || time.frames_per_beat.to_bits() != last.frames_per_beat.to_bits())
        }) {
            dsp.automate(&eq_values(&self.lanes, time));
            self.last_update = Some(time);
        }
        dsp.process(frame)
    }
}
