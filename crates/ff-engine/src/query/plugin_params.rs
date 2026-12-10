use ff_clap::{ClapError, Param, ParamFlags, ParamLookup, StateHandle, describe_state, find_param};
use ff_core::{ClapSound, Command, CommandError, Project, Track};
use serde_json::{Value, json};

use super::plugin_target::Target;
use crate::RequestError;

/// Answers parameter queries using the current instance when the caller owns it.
pub(crate) fn execute<'a>(
    project: &Project,
    command: &Command,
    live: impl FnOnce(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Option<Result<Value, RequestError>> {
    let id = match command {
        Command::PluginParamList { target, .. } | Command::PluginParamGet { target, .. } => target,
        _ => return None,
    };
    Some((|| {
        let target = Target::resolve(project, id)?;
        let sound = target.require_sound()?;
        let params = read(&target, sound, live(id, sound))?;
        let reply = match command {
            Command::PluginParamList {
                find, automatable, ..
            } => {
                json!({"params": list(params, find.as_deref(), *automatable)})
            }
            Command::PluginParamGet { param, .. } => {
                let found =
                    find_param(&params, param).map_err(|error| lookup_error(id, param, error))?;
                json!({"param": row(found)})
            }
            _ => unreachable!("only parameter queries resolve a target"),
        };
        Ok(target.param_reply(sound.clap_id(), reply))
    })())
}

fn list(mut params: Vec<Param>, find: Option<&str>, automatable: bool) -> Vec<Value> {
    params.sort_unstable_by_key(|param| param.id);
    let find = find.map(str::to_lowercase);
    params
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
        .collect()
}

pub(crate) fn lookup_error(id: &str, selector: &str, error: ParamLookup) -> CommandError {
    match error {
        ParamLookup::Unknown => CommandError::new(
            "unknown_param",
            format!("{id}: no CLAP parameter matches {selector:?}."),
            "Use plugin param list to find the ID or name.",
        ),
        ParamLookup::NotUnique(candidates) => CommandError::new(
            "param_not_unique",
            format!(
                "{id}: {selector:?} matches multiple CLAP parameters: {}.",
                candidates.join(", ")
            ),
            "Use the parameter ID or its full module/name.",
        )
        .with_details(json!({"candidates": candidates})),
    }
}

pub(crate) fn instrument(track: &Track) -> Result<&str, CommandError> {
    Ok(Target::Track(track).require_sound()?.clap_id())
}

pub(crate) fn no_params(target: &Target<'_>, plugin: &str) -> CommandError {
    let kind = match target {
        Target::Track(_) => "instrument",
        Target::Effect { .. } => "effect",
    };
    CommandError::new(
        "plugin_no_params",
        format!("{}: CLAP {kind} {plugin:?} has no parameters.", target.id()),
        format!("Choose a CLAP {kind} that exposes parameters."),
    )
}

pub(crate) fn eligible(param: &Param) -> bool {
    param.flags.automatable && !param.flags.read_only && !param.flags.hidden
}

pub(super) fn read(
    target: &Target<'_>,
    sound: &ClapSound,
    live: Option<&StateHandle>,
) -> Result<Vec<Param>, CommandError> {
    let params = parameters(target, sound, live)?;
    if params.is_empty() {
        return Err(no_params(target, sound.clap_id()));
    }
    Ok(params)
}

pub(super) fn parameters(
    target: &Target<'_>,
    sound: &ClapSound,
    live: Option<&StateHandle>,
) -> Result<Vec<Param>, CommandError> {
    let plugin = sound.clap_id();
    let params = live.map_or_else(
        || describe_state(plugin, sound.state().map(AsRef::as_ref)),
        StateHandle::params,
    );
    match params {
        Ok(params) => Ok(params),
        Err(ClapError::NoParams) => Ok(Vec::new()),
        Err(error) => Err(target.unavailable(plugin, error)),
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
