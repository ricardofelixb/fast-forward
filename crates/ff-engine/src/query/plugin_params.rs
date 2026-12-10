use ff_clap::{ClapError, Param, ParamFlags, StateHandle, describe_state};
use ff_core::Track;
use serde_json::{Value, json};

use crate::RequestError;

pub(crate) fn list(
    track: &Track,
    live: Option<&StateHandle>,
    find: Option<&str>,
    automatable: bool,
) -> Result<Value, RequestError> {
    let (plugin, mut params) = read(track, live)?;
    params.sort_unstable_by_key(|param| param.id);
    let find = find.map(str::to_lowercase);
    let rows: Vec<_> = params
        .iter()
        .filter(|param| {
            !param.flags.hidden
                && (!automatable || (param.flags.automatable && !param.flags.read_only))
                && find.as_ref().is_none_or(|find| {
                    let name = param.name.to_lowercase();
                    let module = param.module.to_lowercase();
                    find.split_whitespace()
                        .all(|term| name.contains(term) || module.contains(term))
                })
        })
        .map(row)
        .collect();
    Ok(json!({"track": track.id(), "plugin": plugin, "params": rows}))
}

fn read<'a>(
    track: &'a Track,
    live: Option<&StateHandle>,
) -> Result<(&'a str, Vec<Param>), RequestError> {
    let plugin = track.clap_id().ok_or_else(|| {
        RequestError::new(
            "not_plugin_track",
            format!("{}: track has no CLAP instrument.", track.id()),
            "Use a note track with a CLAP instrument assigned.",
        )
    })?;
    let params = live.map_or_else(
        || describe_state(plugin, track.clap_state().map(AsRef::as_ref)),
        StateHandle::params,
    );
    let params = match params {
        Ok(params) if !params.is_empty() => params,
        Ok(_) | Err(ClapError::NoParams) => {
            return Err(RequestError::new(
                "plugin_no_params",
                format!(
                    "{}: CLAP instrument {plugin:?} has no parameters.",
                    track.id()
                ),
                "Choose a CLAP instrument that exposes parameters.",
            ));
        }
        Err(error) => return Err(ff_dsp::clap_unavailable(track.id(), plugin, error).into()),
    };
    Ok((plugin, params))
}

fn row(param: &Param) -> Value {
    let ParamFlags {
        stepped,
        periodic,
        hidden,
        read_only,
        bypass,
        automatable,
        modulatable,
        is_enum,
        requires_process,
    } = param.flags;
    let flags: Vec<_> = [
        (stepped, "stepped"),
        (periodic, "periodic"),
        (hidden, "hidden"),
        (read_only, "read_only"),
        (bypass, "bypass"),
        (automatable, "automatable"),
        (modulatable, "modulatable"),
        (is_enum, "is_enum"),
        (requires_process, "requires_process"),
    ]
    .into_iter()
    .filter_map(|(set, name)| set.then_some(name))
    .collect();
    json!({
        "id": param.id, "name": param.name, "module": param.module,
        "min": param.min, "max": param.max, "default": param.default,
        "value": param.value, "text": param.text, "flags": flags,
    })
}
