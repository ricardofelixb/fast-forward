use ff_clap::{ClapError, Param, ParamFlags, ParamLookup, StateHandle, describe_state, find_param};
use ff_core::{Command, CommandError, Project, Track};
use serde_json::{Value, json};

use crate::RequestError;

/// Answers parameter queries using the current instance when the caller owns it.
pub(crate) fn execute<'a>(
    project: &Project,
    command: &Command,
    live: impl FnOnce(&Track) -> Option<&'a StateHandle>,
) -> Option<Result<Value, RequestError>> {
    let lookup = |id: &str| -> Result<_, RequestError> {
        let track = project.track(id)?;
        Ok((track, live(track)))
    };
    Some(match command {
        Command::PluginParamList {
            track,
            find,
            automatable,
        } => {
            lookup(track).and_then(|(track, live)| list(track, live, find.as_deref(), *automatable))
        }
        Command::PluginParamGet { track, param } => {
            lookup(track).and_then(|(track, live)| get(track, live, param))
        }
        _ => return None,
    })
}

fn list(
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
                && (!automatable || eligible(param))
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

fn get(track: &Track, live: Option<&StateHandle>, selector: &str) -> Result<Value, RequestError> {
    let (plugin, params) = read(track, live)?;
    let param =
        find_param(&params, selector).map_err(|error| lookup_error(track, selector, error))?;
    Ok(json!({"track": track.id(), "plugin": plugin, "param": row(param)}))
}

pub(crate) fn lookup_error(track: &Track, selector: &str, error: ParamLookup) -> CommandError {
    match error {
        ParamLookup::Unknown => CommandError::new(
            "unknown_param",
            format!("{}: no CLAP parameter matches {selector:?}.", track.id()),
            "Use plugin param list to find the ID or name.",
        ),
        ParamLookup::NotUnique(candidates) => CommandError::new(
            "param_not_unique",
            format!(
                "{}: {selector:?} matches multiple CLAP parameters: {}.",
                track.id(),
                candidates.join(", ")
            ),
            "Use the parameter ID or its full module/name.",
        )
        .with_details(json!({"candidates": candidates})),
    }
}

pub(crate) fn instrument(track: &Track) -> Result<&str, CommandError> {
    track.clap_id().ok_or_else(|| {
        CommandError::new(
            "not_plugin_track",
            format!("{}: track has no CLAP instrument.", track.id()),
            "Use a note track with a CLAP instrument assigned.",
        )
    })
}

pub(crate) fn no_params(track: &Track, plugin: &str) -> CommandError {
    CommandError::new(
        "plugin_no_params",
        format!(
            "{}: CLAP instrument {plugin:?} has no parameters.",
            track.id()
        ),
        "Choose a CLAP instrument that exposes parameters.",
    )
}

pub(crate) fn eligible(param: &Param) -> bool {
    param.flags.automatable && !param.flags.read_only && !param.flags.hidden
}

pub(crate) fn read<'a>(
    track: &'a Track,
    live: Option<&StateHandle>,
) -> Result<(&'a str, Vec<Param>), CommandError> {
    let plugin = instrument(track)?;
    let params = parameters(track, live)?;
    if params.is_empty() {
        return Err(no_params(track, plugin));
    }
    Ok((plugin, params))
}

pub(super) fn parameters(
    track: &Track,
    live: Option<&StateHandle>,
) -> Result<Vec<Param>, CommandError> {
    let plugin = instrument(track)?;
    let params = live.map_or_else(
        || describe_state(plugin, track.clap_state().map(AsRef::as_ref)),
        StateHandle::params,
    );
    match params {
        Ok(params) => Ok(params),
        Err(ClapError::NoParams) => Ok(Vec::new()),
        Err(error) => Err(ff_dsp::clap_unavailable(track.id(), plugin, error)),
    }
}

pub(crate) fn row(param: &Param) -> Value {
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
