//! Speech cues own timing and level summaries, never mic PCM beyond the read scratch.

use std::{
    collections::VecDeque,
    num::NonZeroU16,
    time::{Duration, Instant},
};

use ff_dsp::speech_onset::{
    BAND_HZ, MIN_LEVEL_DBFS, MIN_SPEECH_MS, REFRACTORY_MS, RISE_DB, Rejected, SpeechOnset,
};
use serde_json::{Value, json};

use crate::{
    RequestError,
    history::{Heard, MasterHistory},
    input::{Capture, InputReader, InputRouteState, InputSpan, RecentInput},
    query::listen::position,
};

const LIFETIME: Duration = Duration::from_secs(120);
const RECENT: Duration = Duration::from_secs(20);
const CAPACITY: usize = 16;

#[derive(Debug, Default)]
pub(super) struct Cues {
    pub(super) enabled: bool,
    input: Option<Attachment>,
    device: Option<String>,
    channel: Option<NonZeroU16>,
    gain_db: f64,
    state: &'static str,
    rejected: Rejected,
    highest: u64,
    entries: VecDeque<Cue>,
}

#[derive(Debug)]
struct Attachment {
    reader: InputReader,
    detector: SpeechOnset,
    scratch: Box<[f32]>,
    spans: VecDeque<(u64, InputSpan)>,
    next: u64,
    rate: u32,
}

#[derive(Clone, Debug)]
pub(super) struct Cue {
    pub(super) heard: Heard,
    pub(super) at: Instant,
    id: String,
    level: f64,
    uncertainty_ms: u128,
}

impl Cue {
    pub(super) fn listen(&self, offset: f64) -> Value {
        json!({"id":self.id, "onset":position(self.heard.beat),
            "onset_in_wav_s":offset, "uncertainty_ms":self.uncertainty_ms})
    }

    fn summary(&self, now: Instant) -> Value {
        json!({"id":self.id,"onset":position(self.heard.beat),"transport":self.heard.transport,
            "revision":self.heard.revision,"level_dbfs":(self.level * 10.0).round() / 10.0,
            "uncertainty_ms":self.uncertainty_ms,"ago_s":now.saturating_duration_since(self.at).as_secs_f64()})
    }
}

impl Cues {
    pub(super) fn enable(
        &mut self,
        capture: &mut Capture,
        channel: NonZeroU16,
        gain_db: f64,
        live_output: bool,
        hum: bool,
    ) -> Result<(), RequestError> {
        capture.require_enabled()?;
        if self.input.is_some() {
            return Ok(());
        }
        if !live_output {
            return Err(RequestError::new(
                "cue_no_output",
                "Cues need live audio output.",
                "Start fast-forward serve without --no-audio and check fast-forward status for an output device.",
            ));
        }
        if hum {
            return Err(busy("hum"));
        }
        let reader = capture.attach_channel(channel)?;
        let route = reader.snapshot().expect("attached reader has a route");
        let rate = route.sample_rate_hz.ok_or_else(|| {
            RequestError::new(
                "cue_no_input",
                "Cues need a selected input.",
                "Run fast-forward input list, then fast-forward input select ID.",
            )
        })?;
        self.device = route.device_id.map(|id| {
            capture
                .list()
                .unwrap_or_default()
                .into_iter()
                .find(|device| device.id == id)
                .map_or(id, |device| device.name)
        });
        self.channel = Some(channel);
        self.gain_db = gain_db;
        self.state = "active";
        self.enabled = true;
        self.input = Some(Attachment {
            reader,
            rate,
            detector: SpeechOnset::new(rate).with_gain_db(gain_db),
            scratch: vec![0.0; (rate as usize / 10).clamp(1, 512)].into_boxed_slice(),
            spans: VecDeque::new(),
            next: 0,
        });
        Ok(())
    }

    pub(super) fn disable(&mut self) {
        *self = Self {
            highest: self.highest,
            ..Self::default()
        };
    }

    pub(super) fn detach(&mut self, lost: bool) {
        if self.enabled {
            self.state = if lost { "lost" } else { "off" };
        }
        if let Some(active) = self.input.take() {
            self.rejected = add_counts(self.rejected, active.detector.rejected());
        }
    }

    pub(super) fn reset_history(&mut self) {
        self.entries.clear();
        if let Some(input) = &mut self.input {
            input.reader.discard_pending();
            input.reset();
        }
    }

    pub(super) fn status(&self, now: Instant) -> Value {
        let rejected = self.input.as_ref().map_or(self.rejected, |input| {
            add_counts(self.rejected, input.detector.rejected())
        });
        json!({"enabled":self.enabled,"input":{"device":self.device,"channel":self.channel,
            "state":if self.enabled { self.state } else { "off" }},
            "detector":{"band_hz":BAND_HZ,"min_speech_ms":MIN_SPEECH_MS,"rise_db":RISE_DB,
                "min_level_dbfs":MIN_LEVEL_DBFS,"gain_db":self.gain_db,"refractory_ms":REFRACTORY_MS},
            "rejected":rejected,"cues":self.entries.iter().map(|cue| cue.summary(now)).collect::<Vec<_>>()})
    }

    pub(super) fn select(&self, id: &str, now: Instant) -> Result<&Cue, RequestError> {
        if !self.enabled {
            return Err(RequestError::new(
                "cue_disabled",
                "Speech cues are disabled.",
                "With the user's consent, select an input and run fast-forward cue enable.",
            ));
        }
        if id == "latest" {
            return self.entries.back().filter(|cue| now.saturating_duration_since(cue.at) <= RECENT)
                .ok_or_else(|| RequestError::new("cue_none_recent", "No cue in the last 20 s.",
                    "Run fast-forward cue list and pass a cue ID, or choose beats with --from and --to."));
        }
        self.entries
            .iter()
            .find(|cue| cue.id == id)
            .ok_or_else(|| expired(id))
    }

    pub(super) fn poll(&mut self, history: Option<&MasterHistory>, now: Instant) {
        let Some(history) = history.filter(|_| self.enabled) else {
            return;
        };
        self.entries.retain(|cue| {
            now.saturating_duration_since(cue.at) < LIFETIME && history.retains(cue.heard)
        });
        let Some(input) = &mut self.input else { return };
        if !input
            .reader
            .snapshot()
            .is_some_and(|route| route.state == InputRouteState::Active)
        {
            self.detach(true);
            return;
        }
        for _ in 0..32 {
            let span = match input
                .reader
                .try_read_recent(&mut input.scratch, u64::from(input.rate) / 10)
            {
                Some(RecentInput::Span(span)) => span,
                Some(RecentInput::Discarded(_)) => {
                    input.reset();
                    break;
                }
                None => break,
            };
            if span.discontinuity {
                input.reset();
            }
            input.spans.push_back((input.next, span));
            input.next += span.frames as u64;
            let since = input.next.saturating_sub(u64::from(input.rate) / 4);
            while input
                .spans
                .front()
                .is_some_and(|(first, span)| first + span.frames as u64 <= since)
            {
                input.spans.pop_front();
            }
            for sample in &mut input.scratch[..span.frames] {
                let Some(onset) = input.detector.push(std::mem::take(sample)) else {
                    continue;
                };
                let evidence = input.detector.take_evidence();
                let Some((at, block)) = input.spans.iter().rev().find_map(|&(first, span)| {
                    let frame = usize::try_from(onset.frame.checked_sub(first)?).ok()?;
                    if frame >= span.frames {
                        return None;
                    }
                    let delta = span.callback_frames - span.callback_offset - frame;
                    let duration =
                        |frames| Duration::from_secs_f64(frames as f64 / f64::from(input.rate));
                    Some((
                        span.callback_at.checked_sub(duration(delta))?,
                        duration(span.callback_frames),
                    ))
                }) else {
                    continue;
                };
                let Some(heard) = history.heard(at) else {
                    continue;
                };
                if !input.reader.is_current(span.generation) {
                    continue;
                }
                let bleed = history.master_bleed(at, &evidence);
                input.detector.resolve(onset, bleed);
                if !bleed {
                    self.highest += 1;
                    if self.entries.len() == CAPACITY {
                        self.entries.pop_front();
                    }
                    self.entries.push_back(Cue {
                        heard,
                        at,
                        id: format!("q{}", self.highest),
                        level: onset.level_dbfs,
                        uncertainty_ms: (block + heard.buffer + Duration::from_millis(10))
                            .as_nanos()
                            .div_ceil(1_000_000),
                    });
                }
            }
        }
    }
}

impl Attachment {
    fn reset(&mut self) {
        self.detector.reset();
        self.spans.clear();
        self.next = 0;
    }
}

fn add_counts(a: Rejected, b: Rejected) -> Rejected {
    Rejected {
        short: a.short + b.short,
        quiet: a.quiet + b.quiet,
        bleed: a.bleed + b.bleed,
        refractory: a.refractory + b.refractory,
    }
}

pub(super) fn busy(owner: &str) -> RequestError {
    RequestError::new(
        "input_busy",
        "An input reader is already attached.",
        &format!("Run fast-forward {owner} disable first."),
    )
}

pub(super) fn expired(id: &str) -> RequestError {
    RequestError::new(
        "cue_expired",
        format!("{id} is no longer available."),
        "Cues last 120 s and only while their audio is in the 30 s history; choose beats with --from and --to.",
    )
}
