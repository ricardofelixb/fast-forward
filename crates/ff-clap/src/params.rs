use std::ffi::CString;

use clack_extensions::params::{ParamInfo, ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_host::{events::event_types::ParamValueEvent, prelude::*};

use crate::{ClapError, Instance};

/// Parameter automation events reserved per processor block, apart from queued edits.
pub const AUTOMATION_EVENTS: usize = 128;
pub(crate) const PARAM_QUEUE: usize = 64;
pub(crate) type ParamChange = (ClapId, f64);

/// One scheduled parameter value on the absolute sample timeline.
#[derive(Clone, Copy, Debug)]
pub struct ParamEdge {
    /// Absolute mix frame.
    pub frame: usize,
    /// Stable parameter ID.
    pub id: u32,
    /// Plain, unnormalized parameter value.
    pub value: f64,
}

impl ParamEdge {
    pub(crate) fn event(self, start: usize, len: usize) -> Result<ParamValueEvent, ClapError> {
        let offset = self
            .frame
            .checked_sub(start)
            .filter(|&offset| offset < len && self.value.is_finite())
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or(ClapError::RenderSettings)?;
        let id = ClapId::from_raw(self.id).ok_or(ClapError::UnknownParam(self.id))?;
        Ok(ParamValueEvent::new(
            offset,
            id,
            Pckn::match_all(),
            self.value,
        ))
    }
}

/// Metadata and current value of one plugin parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Stable ID within this plugin.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Slash-separated module path, empty at the root.
    pub module: String,
    /// Minimum plain value.
    pub min: f64,
    /// Maximum plain value.
    pub max: f64,
    /// Default plain value.
    pub default: f64,
    /// Current plain value.
    pub value: f64,
    /// Plugin-formatted value, if available.
    pub text: Option<String>,
    /// Capabilities reported by the plugin.
    pub flags: ParamFlags,
}

/// Independent capabilities reported by the plugin for a parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLAP parameter flags"
)]
pub struct ParamFlags {
    /// Only integer values are valid.
    pub stepped: bool,
    /// The value wraps around its range.
    pub periodic: bool,
    /// The control should not be displayed by default.
    pub hidden: bool,
    /// The host cannot change the value.
    pub read_only: bool,
    /// The control toggles plugin bypass.
    pub bypass: bool,
    /// The plugin accepts host automation for this parameter.
    pub automatable: bool,
    /// The plugin accepts modulation for this parameter.
    pub modulatable: bool,
    /// Values represent named choices.
    pub is_enum: bool,
    /// Changes must go through processing while the plugin is active.
    pub requires_process: bool,
}

impl ParamFlags {
    fn from_clap(flags: ParamInfoFlags) -> Self {
        Self {
            stepped: flags.contains(ParamInfoFlags::IS_STEPPED),
            periodic: flags.contains(ParamInfoFlags::IS_PERIODIC),
            hidden: flags.contains(ParamInfoFlags::IS_HIDDEN),
            read_only: flags.contains(ParamInfoFlags::IS_READONLY),
            bypass: flags.contains(ParamInfoFlags::IS_BYPASS),
            automatable: flags.contains(ParamInfoFlags::IS_AUTOMATABLE),
            modulatable: flags.contains(ParamInfoFlags::IS_MODULATABLE),
            is_enum: flags.contains(ParamInfoFlags::IS_ENUM),
            requires_process: flags.contains(ParamInfoFlags::REQUIRES_PROCESS),
        }
    }
}

/// An operation to apply to a plugin instance.
#[derive(Clone, Debug)]
pub enum Edit {
    /// Set one parameter.
    Param {
        /// Stable ID within the plugin.
        id: u32,
        /// Value to set.
        value: ParamValue,
    },
    /// Look up a parameter and set it on the same instance.
    ParamBySelector {
        /// Decimal ID, name or qualified module/name.
        selector: String,
        /// Value to set.
        value: ParamValue,
    },
    /// Load a preset on an inactive instance.
    Preset {
        /// File or built-in location supplied by the provider.
        location: crate::PresetLocation,
        /// Provider key for a preset within that location, if any.
        load_key: Option<CString>,
    },
}

/// A parameter edit's input value.
#[derive(Clone, Debug)]
pub enum ParamValue {
    /// Plain, unnormalized value.
    Plain(f64),
    /// Text to parse with the plugin's own conversion.
    Text(String),
}

/// Saved state and any parameter readback after an edit.
#[derive(Debug)]
pub struct Edited {
    /// Complete state bytes produced by the plugin.
    pub bytes: Vec<u8>,
    /// The edited and previous parameter values, in that order, for a parameter edit.
    pub params: Option<(Param, Param)>,
}

/// The outcome of offering a parameter edit to a live instrument.
#[derive(Debug)]
pub enum LiveEdit {
    /// The running instance consumed the change.
    Applied {
        /// The edited parameter read back from the instance.
        param: Param,
        /// The parameter before the edit.
        previous: Box<Param>,
    },
    /// The caller should edit saved state using this resolved plain value.
    Fallback {
        /// The stable parameter ID found on the running instance.
        id: u32,
        /// The plain value validated and converted on the running instance.
        value: f64,
    },
}

/// A parameter selector did not identify one parameter.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParamLookup {
    /// Nothing matched the selector.
    #[error("no matching CLAP parameter")]
    Unknown,
    /// Multiple parameters matched, listed by their qualified names.
    #[error("ambiguous CLAP parameter: {0:?}")]
    NotUnique(Vec<String>),
}

/// Finds a parameter by decimal ID, exact name, or qualified `module/name`.
/// Name matching ignores case and checks unqualified names first.
///
/// # Errors
/// Returns an error when the selector has no match or multiple matches.
pub fn find_param<'a>(params: &'a [Param], key: &str) -> Result<&'a Param, ParamLookup> {
    if !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()) {
        let id = key
            .parse::<u32>()
            .map_err(|_overflow| ParamLookup::Unknown)?;
        return params
            .iter()
            .find(|p| p.id == id)
            .ok_or(ParamLookup::Unknown);
    }
    let key = key.to_lowercase();
    let mut names = params
        .iter()
        .filter(|p| p.name.to_lowercase() == key)
        .peekable();
    if names.peek().is_some() {
        unique(names)
    } else {
        unique(
            params
                .iter()
                .filter(|p| qualified_name(p).to_lowercase() == key),
        )
    }
}

fn qualified_name(param: &Param) -> String {
    if param.module.is_empty() {
        param.name.clone()
    } else {
        format!("{}/{}", param.module, param.name)
    }
}

fn unique<'a>(mut matches: impl Iterator<Item = &'a Param>) -> Result<&'a Param, ParamLookup> {
    let first = matches.next().ok_or(ParamLookup::Unknown)?;
    if let Some(second) = matches.next() {
        return Err(ParamLookup::NotUnique(
            [first, second]
                .into_iter()
                .chain(matches)
                .map(qualified_name)
                .collect(),
        ));
    }
    Ok(first)
}

impl Instance {
    pub(crate) fn params(&mut self) -> Result<Vec<Param>, ClapError> {
        self.read_params(true)
    }

    fn read_params(&mut self, include_text: bool) -> Result<Vec<Param>, ClapError> {
        let plugin = self.0.plugin_handle();
        let params = plugin
            .get_extension::<PluginParams>()
            .ok_or(ClapError::NoParams)?;
        let mut buffer = ParamInfoBuffer::new();
        Ok((0..params.count(&plugin))
            .filter_map(|index| {
                let info = params.get_info(&plugin, index, &mut buffer)?;
                read_param(plugin, params, &info, include_text)
            })
            .collect())
    }

    pub(crate) fn edit_param(&mut self, edit: Edit) -> Result<(Param, Param), ClapError> {
        let (change, previous) = self.resolve_param(edit)?;
        self.flush_param(change)?;
        Ok((self.param(change.0)?, previous))
    }

    pub(crate) fn resolve_param(&mut self, edit: Edit) -> Result<(ParamChange, Param), ClapError> {
        let (id, value) = match edit {
            Edit::Preset { .. } => return Err(ClapError::PresetRequiresInactive),
            Edit::Param { id, value } => (id, value),
            Edit::ParamBySelector { selector, value } => {
                // Lookup does not need display text. Format only the selected writable parameter.
                let params = self.read_params(false)?;
                if params.is_empty() {
                    return Err(ClapError::NoParams);
                }
                (find_param(&params, &selector)?.id, value)
            }
        };
        let plugin = self.0.plugin_handle();
        let params = plugin
            .get_extension::<PluginParams>()
            .ok_or(ClapError::NoParams)?;
        let id = ClapId::from_raw(id).ok_or(ClapError::UnknownParam(id))?;
        let (value, previous) = with_param_info(plugin, params, id, |info| {
            let value = edit_value(plugin, params, info, value)?;
            let previous = read_param(plugin, params, info, true)
                .ok_or_else(|| ClapError::UnknownParam(id.get()))?;
            Ok((value, previous))
        })?;
        Ok(((id, value), previous))
    }

    pub(crate) fn flush_param(&mut self, (id, value): ParamChange) -> Result<(), ClapError> {
        let params = self
            .0
            .plugin_handle()
            .get_extension::<PluginParams>()
            .ok_or(ClapError::NoParams)?;
        let mut inactive = self
            .0
            .inactive_plugin_handle()
            .expect("main-thread parameter flush requires an inactive plugin");
        let events = [ParamValueEvent::new(0, id, Pckn::match_all(), value)];
        params.flush(
            &mut inactive,
            &InputEvents::from_buffer(&events),
            &mut OutputEvents::void(),
        );
        self.dispatch_callback();
        Ok(())
    }

    pub(crate) fn param(&mut self, id: ClapId) -> Result<Param, ClapError> {
        let plugin = self.0.plugin_handle();
        let params = plugin
            .get_extension::<PluginParams>()
            .ok_or(ClapError::NoParams)?;
        with_param_info(plugin, params, id, |info| {
            read_param(plugin, params, info, true).ok_or_else(|| ClapError::UnknownParam(id.get()))
        })
    }
}

fn with_param_info<T>(
    plugin: PluginMainThreadHandle<'_>,
    params: PluginParams,
    id: ClapId,
    inspect: impl FnOnce(&ParamInfo<'_>) -> Result<T, ClapError>,
) -> Result<T, ClapError> {
    let mut buffer = ParamInfoBuffer::new();
    for index in 0..params.count(&plugin) {
        if let Some(info) = params.get_info(&plugin, index, &mut buffer)
            && info.id == id
        {
            return inspect(&info);
        }
    }
    Err(ClapError::UnknownParam(id.get()))
}

fn edit_value(
    plugin: PluginMainThreadHandle<'_>,
    params: PluginParams,
    info: &ParamInfo<'_>,
    value: ParamValue,
) -> Result<f64, ClapError> {
    if info.flags.contains(ParamInfoFlags::IS_READONLY) {
        return Err(ClapError::ReadOnly(info.id.get()));
    }
    let value = match value {
        ParamValue::Plain(value) => value,
        ParamValue::Text(text) => {
            let text = CString::new(text).map_err(|_nul| ClapError::ParamText)?;
            params
                .text_to_value(&plugin, info.id, &text)
                .ok_or(ClapError::ParamText)?
        }
    };
    let range = info.min_value..=info.max_value;
    let rounded = if info.flags.contains(ParamInfoFlags::IS_STEPPED) {
        value.round()
    } else {
        value
    };
    if value.is_finite() && range.contains(&value) && range.contains(&rounded) {
        Ok(rounded)
    } else {
        Err(ClapError::ParamRange {
            min: info.min_value,
            max: info.max_value,
        })
    }
}

fn read_param(
    plugin: PluginMainThreadHandle<'_>,
    params: PluginParams,
    info: &ParamInfo<'_>,
    include_text: bool,
) -> Option<Param> {
    let value = params.get_value(&plugin, info.id)?;
    let text = if include_text {
        let mut buffer = [0; 1024];
        params
            .value_to_text(&plugin, info.id, value, &mut buffer)
            .ok()
            .map(|text| String::from_utf8_lossy(text).into_owned())
    } else {
        None
    };
    Some(Param {
        id: info.id.get(),
        name: String::from_utf8_lossy(info.name).into_owned(),
        module: String::from_utf8_lossy(info.module).into_owned(),
        min: info.min_value,
        max: info.max_value,
        default: info.default_value,
        value,
        text,
        flags: ParamFlags::from_clap(info.flags),
    })
}
