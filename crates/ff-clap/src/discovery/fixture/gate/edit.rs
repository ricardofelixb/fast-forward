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
/// Makes this fixture instance report a change after writing its next snapshot.
pub static FIXTURE_LATE_DIRTY: AtomicU32 = AtomicU32::new(0);

pub(super) struct Gain {
    index: u32,
    value: AtomicU8,
    pending: AtomicU8,
}

impl Gain {
    pub(super) const fn new(index: u32) -> Self {
        Self {
            index,
            value: AtomicU8::new(128),
            pending: AtomicU8::new(NO_EDIT),
        }
    }

    pub(super) fn value(&self) -> u8 {
        self.value.load(Ordering::Acquire)
    }

    pub(super) fn set(&self, value: u8) {
        self.value.store(value, Ordering::Release);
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
        1
    }

    fn get_info(&self, index: u32, writer: &mut ParamInfoWriter<'_>) {
        if index == 0 {
            writer.set(&ParamInfo {
                id: GAIN,
                flags: ParamInfoFlags::IS_STEPPED,
                min_value: 0.0,
                max_value: 128.0,
                default_value: 128.0,
                cookie: Cookie::empty(),
                name: b"Gain",
                module: b"",
            });
        }
    }

    fn get_value(&self, param: ClapId) -> Option<f64> {
        (param == GAIN).then(|| f64::from(self.shared.edit.value()))
    }

    fn value_to_text(
        &self,
        _: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter<'_>,
    ) -> fmt::Result {
        write!(writer, "{value}")
    }

    fn text_to_value(&self, _: ClapId, text: &CStr) -> Option<f64> {
        text.to_str().ok()?.parse().ok()
    }

    fn flush(&self, _: &InputEvents<'_>, output: &mut OutputEvents<'_>) {
        if self.shared.check(false).is_ok() {
            self.shared.edit.flush(output);
        }
    }
}

impl PluginAudioProcessorParams for Processor<'_> {
    fn flush(&mut self, _: &InputEvents<'_>, output: &mut OutputEvents<'_>) {
        if self.shared.check(true).is_ok() {
            self.shared.edit.flush(output);
        }
    }
}
