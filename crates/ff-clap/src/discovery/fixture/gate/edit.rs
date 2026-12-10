use std::{
    ffi::CStr,
    fmt::{self, Write as _},
    sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering},
};

use clack_extensions::{
    params::{
        HostParams, ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter,
        PluginAudioProcessorParams, PluginMainThreadParams,
    },
    state::HostState,
};
use clack_plugin::{events::event_types::ParamValueEvent, prelude::*, utils::Cookie};

use super::{FAILURE, Main, Processor};

static EDIT: AtomicU64 = AtomicU64::new(0);
const GAIN: ClapId = ClapId::new(0);
const LEVEL: ClapId = ClapId::new(1);
const FILTER_LEVEL: ClapId = ClapId::new(2);
const NO_EDIT: u8 = u8::MAX;

/// Simulates a GUI gain edit on a 1-based fixture instance, using either params or state.
pub fn fixture_edit_gain(instance: u32, gain: u8, via_params: bool) {
    EDIT.store(
        (u64::from(instance) << 32) | (u64::from(via_params) << 8) | u64::from(gain),
        Ordering::Release,
    );
}

/// Makes this fixture instance refuse to save, or disables failure when zero.
pub static FIXTURE_FAIL_SAVE: AtomicU32 = AtomicU32::new(0);
/// Makes this fixture instance reject its next load after touching its state.
pub static FIXTURE_FAIL_LOAD: AtomicU32 = AtomicU32::new(0);
/// Makes this fixture instance report a change after writing its next snapshot.
pub static FIXTURE_LATE_DIRTY: AtomicU32 = AtomicU32::new(0);

pub(super) struct Controls {
    index: u32,
    value: AtomicU8,
    pending: AtomicU8,
    level: AtomicU64,
}

impl Controls {
    pub(super) const fn new(index: u32) -> Self {
        Self {
            index,
            value: AtomicU8::new(128),
            pending: AtomicU8::new(NO_EDIT),
            level: AtomicU64::new(1.0_f64.to_bits()),
        }
    }

    pub(super) fn value(&self) -> u8 {
        self.value.load(Ordering::Acquire)
    }

    pub(super) fn set(&self, value: u8) {
        self.value.store(value, Ordering::Release);
    }

    pub(super) fn level(&self) -> f64 {
        f64::from_bits(self.level.load(Ordering::Acquire))
    }

    pub(super) fn set_level(&self, value: f64) {
        self.level.store(value.to_bits(), Ordering::Release);
    }

    #[expect(clippy::cast_possible_truncation, reason = "fixture samples are f32")]
    pub(super) fn amplitude(&self) -> f32 {
        (f64::from(self.value()) / 128.0 * self.level()) as f32
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Gain is a stepped value in 0..=128"
    )]
    pub(super) fn apply_value(&self, event: &ParamValueEvent, read_only: bool) {
        let value = event.value();
        match event.param_id() {
            Some(GAIN) if (0.0..=128.0).contains(&value) => self.set(value as u8),
            Some(LEVEL) if !read_only && (0.0..=1.0).contains(&value) => self.set_level(value),
            _ => {}
        }
    }

    pub(super) fn has_edit(&self) -> bool {
        EDIT.load(Ordering::Acquire) >> 32 == u64::from(self.index)
    }

    fn flush(&self, output: &mut OutputEvents<'_>) {
        let value = self.pending.swap(NO_EDIT, Ordering::AcqRel);
        if value != NO_EDIT {
            self.set(value);
            let _reported = output.try_push(ParamValueEvent::new(
                0,
                GAIN,
                Pckn::match_all(),
                f64::from(value),
            ));
        }
    }
}

impl Main<'_> {
    pub(super) fn apply_edit(&self) {
        let gain = &self.shared.edit;
        let edit = EDIT.load(Ordering::Acquire);
        if edit >> 32 != u64::from(gain.index)
            || EDIT
                .compare_exchange(edit, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        let value = edit.to_le_bytes()[0];
        if edit & 256 == 0 {
            gain.set(value);
            self.mark_dirty();
        } else {
            gain.pending.store(value, Ordering::Release);
            if let Some(params) = self.host.get_extension::<HostParams>() {
                params.request_flush(&self.shared.host);
            }
        }
    }

    fn mark_dirty(&self) {
        if let Some(state) = self.host.get_extension::<HostState>() {
            state.mark_dirty(&self.host);
        }
    }

    pub(super) fn before_save(&self) -> Result<(), PluginError> {
        if FIXTURE_FAIL_SAVE.load(Ordering::Acquire) == self.shared.edit.index {
            return Err(FAILURE);
        }
        Ok(())
    }

    pub(super) fn after_load(&self) -> Result<(), PluginError> {
        if self.active.get() {
            super::FIXTURE_LIVE_LOADS.fetch_add(1, Ordering::Relaxed);
            self.mark_dirty();
        }
        if FIXTURE_FAIL_LOAD
            .compare_exchange(
                self.shared.edit.index,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            return Err(FAILURE);
        }
        Ok(())
    }

    pub(super) fn after_save(&self) {
        let gain = &self.shared.edit;
        if FIXTURE_LATE_DIRTY
            .compare_exchange(gain.index, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            gain.set(gain.value().saturating_sub(1));
            self.mark_dirty();
        }
    }
}

impl PluginMainThreadParams for Main<'_> {
    fn count(&self) -> u32 {
        if self.shared.check(false).is_ok() {
            2 + u32::from(self.shared.duplicate_names)
        } else {
            0
        }
    }

    fn get_info(&self, index: u32, writer: &mut ParamInfoWriter<'_>) {
        if self.shared.check(false).is_err() {
            return;
        }
        // The GUI fixture declares its automatable Gain after Level, out of ID order.
        let index = index ^ u32::from(self.shared.gui);
        let (id, name, module, max, mut flags): (_, &[u8], &[u8], _, _) = match index {
            0 => (GAIN, b"Gain", b"", 128.0, ParamInfoFlags::IS_STEPPED),
            1 => (
                LEVEL,
                b"Level",
                b"Amp",
                1.0,
                if self.shared.read_only {
                    ParamInfoFlags::IS_READONLY
                } else {
                    ParamInfoFlags::IS_AUTOMATABLE
                },
            ),
            2 if self.shared.duplicate_names => (
                FILTER_LEVEL,
                b"Level",
                b"Filter",
                1.0,
                ParamInfoFlags::IS_AUTOMATABLE,
            ),
            _ => return,
        };
        if id == GAIN && self.shared.gui {
            flags |= ParamInfoFlags::IS_AUTOMATABLE;
        }
        writer.set(&ParamInfo {
            id,
            flags,
            min_value: 0.0,
            max_value: max,
            default_value: max,
            cookie: Cookie::empty(),
            name,
            module,
        });
    }

    fn get_value(&self, param: ClapId) -> Option<f64> {
        self.shared.check(false).ok()?;
        match param {
            GAIN => Some(f64::from(self.shared.edit.value())),
            LEVEL => Some(self.shared.edit.level()),
            FILTER_LEVEL if self.shared.duplicate_names => Some(1.0),
            _ => None,
        }
    }

    fn value_to_text(
        &self,
        param: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter<'_>,
    ) -> fmt::Result {
        self.shared
            .check(false)
            .map_err(|_wrong_thread| fmt::Error)?;
        match param {
            GAIN => write!(writer, "{value}"),
            LEVEL if !self.shared.read_only => write!(writer, "{value:.2}"),
            _ => Err(fmt::Error),
        }
    }

    fn text_to_value(&self, _: ClapId, text: &CStr) -> Option<f64> {
        self.shared.check(false).ok()?;
        if let Some(events) = &self.events {
            events.param_text();
        }
        text.to_str().ok()?.parse().ok()
    }

    fn flush(&self, input: &InputEvents<'_>, output: &mut OutputEvents<'_>) {
        if !self.active.get() && self.shared.check(false).is_ok() {
            for event in input
                .iter()
                .filter_map(UnknownEvent::as_event::<ParamValueEvent>)
            {
                self.shared.edit.apply_value(event, self.shared.read_only);
            }
            self.shared.edit.flush(output);
        }
    }
}

impl PluginAudioProcessorParams for Processor<'_> {
    fn flush(&mut self, _: &InputEvents<'_>, output: &mut OutputEvents<'_>) {
        if self.check_audio().is_ok() {
            self.shared.edit.flush(output);
        }
    }
}
