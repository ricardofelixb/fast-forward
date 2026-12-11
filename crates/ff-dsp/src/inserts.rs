use std::{mem, sync::Arc};

use ff_clap::BlockTime;
use ff_core::{CommandError, DetectorSource, EqBandKind, Insert, InsertEffect, Project, Track};

use crate::{
    Compressor, CompressorSettings,
    automation::{AutomationFrame, ParamLane, prepare_params},
    clap_effect::{ClapSlot, PrepareEffect},
    effects::Stereo,
    eq::{EqBand, EqBandKind as DspBandKind, EqError, EqSettings, Equalizer, frequency_ceiling},
};

#[derive(Debug, Default)]
pub(crate) struct InsertChain(Box<[Slot]>);

#[derive(Debug)]
struct Slot {
    id: u64,
    bypassed: bool,
    processor: Processor,
}

#[derive(Debug)]
enum Processor {
    Compressor { dsp: Compressor, detector: Detector },
    Eq(Box<EqProcessor>),
    Clap(Box<ClapSlot>),
    Unavailable,
}

#[derive(Debug)]
struct EqProcessor {
    settings: EqSettings,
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

    pub(crate) fn reset_params(&mut self) {
        for slot in &mut self.0 {
            if let Processor::Clap(clap) = &mut slot.processor {
                clap.reset_params();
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
    ) -> Result<Stereo, CommandError> {
        for slot in &mut self.0 {
            if !slot.bypassed {
                frame = slot.processor.process(frame, sources, time, automation)?;
            } else if let Processor::Clap(clap) = &mut slot.processor {
                clap.advance_bypassed(time);
            }
        }
        Ok(frame)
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
            bypassed: insert.bypassed(),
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
            InsertEffect::Compressor { settings, detector } => Self::Compressor {
                dsp: Compressor::new(
                    CompressorSettings {
                        threshold_db: settings.threshold_db,
                        ratio: settings.ratio,
                        attack_ms: settings.attack_ms,
                        release_ms: settings.release_ms,
                        makeup_db: settings.makeup_db,
                    },
                    rate,
                ),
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
            },
            InsertEffect::Eq { bands } => {
                let bands = bands.map(|band| EqBand {
                    kind: match band.kind {
                        EqBandKind::LowShelf => DspBandKind::LowShelf,
                        EqBandKind::Peak { q } => DspBandKind::Peak { q },
                        EqBandKind::HighShelf => DspBandKind::HighShelf,
                        EqBandKind::HighPass { slope_db } => DspBandKind::HighPass { slope_db },
                        EqBandKind::LowPass { slope_db } => DspBandKind::LowPass { slope_db },
                    },
                    // Preserve the saved frequency when a device has a low Nyquist limit.
                    frequency_hz: band.frequency_hz.min(frequency_ceiling(f64::from(rate))),
                    gain_db: band.gain_db,
                });
                let settings = match EqSettings::new(rate, bands) {
                    Err(EqError::SampleRate) => return Self::Unavailable,
                    settings => settings.expect("validated project bands fit the DSP bounds"),
                };
                Self::Eq(Box::new(EqProcessor {
                    settings,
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
            Self::Compressor { dsp, detector } => {
                let key = match *detector {
                    Detector::Internal => None,
                    Detector::External(index) => Some(sources[index]),
                };
                dsp.process(frame, key)
            }
            Self::Eq(eq) => eq
                .dsp
                .as_mut()
                .expect("installed EQ owns its processor")
                .process(frame),
            Self::Clap(clap) => return clap.process(frame, time, Some(automation)),
            Self::Unavailable => frame,
        })
    }
}
