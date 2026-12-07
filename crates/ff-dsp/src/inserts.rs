use std::mem;

use ff_core::{DetectorSource, Insert, InsertEffect, Project, Track};

use crate::{Compressor, CompressorSettings, effects::Stereo};

#[derive(Debug, Default)]
pub(crate) struct InsertChain(Box<[Slot]>);

#[derive(Debug)]
struct Slot {
    bypassed: bool,
    processor: Processor,
}

#[derive(Debug)]
enum Processor {
    Compressor { dsp: Compressor, detector: Detector },
    Unavailable,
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

impl InsertChain {
    pub(crate) fn compile(project: &Project, track: &Track, rate: u32) -> Self {
        Self(
            track
                .inserts()
                .iter()
                .map(|insert| Slot {
                    bypassed: insert.bypassed(),
                    processor: Processor::compile(project, insert, rate),
                })
                .collect(),
        )
    }

    pub(crate) fn prepare(project: &Project, track: &Track, old: &Track, rate: u32) -> InsertEdit {
        InsertEdit {
            chain: Self::compile(project, track, rate),
            previous: track
                .inserts()
                .iter()
                .map(|insert| old.inserts().iter().position(|old| old.id() == insert.id()))
                .collect(),
        }
    }

    pub(crate) fn replace(&mut self, edit: &mut InsertEdit) {
        for (slot, &index) in edit.chain.0.iter_mut().zip(&edit.previous) {
            if let Some(previous) = index.and_then(|index| self.0.get(index)) {
                slot.processor.carry_state(&previous.processor);
            }
        }
        mem::swap(self, &mut edit.chain);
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

    pub(crate) fn process(&mut self, mut frame: Stereo, sources: &[Stereo]) -> Stereo {
        for slot in &mut self.0 {
            if !slot.bypassed {
                frame = slot.processor.process(frame, sources);
            }
        }
        frame
    }
}

impl Processor {
    fn compile(project: &Project, insert: &Insert, rate: u32) -> Self {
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
            InsertEffect::Eq { .. } => Self::Unavailable,
        }
    }

    fn carry_state(&mut self, previous: &Self) {
        if let (Self::Compressor { dsp, .. }, Self::Compressor { dsp: old, .. }) = (self, previous)
        {
            dsp.carry_reduction(old);
        }
    }

    fn process(&mut self, frame: Stereo, sources: &[Stereo]) -> Stereo {
        match self {
            Self::Compressor { dsp, detector } => {
                let key = match *detector {
                    Detector::Internal => None,
                    Detector::External(index) => Some(sources[index]),
                };
                dsp.process(frame, key)
            }
            Self::Unavailable => frame,
        }
    }
}
