use ff_clap::{ParamLookup, StateHandle, find_param};
use ff_core::{
    AutomationParam, ClapSound, Command, CommandError, ControlOwner, Project, Ticks,
    block_automation_limit, split_param_target,
};
use serde_json::{Value, json};

use super::{plugin_params, plugin_target::Target};
use crate::RequestError;

pub(super) fn execute<'a>(
    project: &Project,
    command: &Command,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Option<Result<Value, RequestError>> {
    Some(match command {
        Command::AutomationTargets { track, all } => project
            .control_owner(track)
            .map(|owner| targets(project, owner, *all, live))
            .map_err(Into::into),
        Command::AutomationList { track, target, at } => (|| {
            command.validate()?;
            list(project, track.as_deref(), target.as_deref(), *at, live).map_err(Into::into)
        })(),
        _ => return None,
    })
}

fn targets<'a>(
    project: &Project,
    owner: ControlOwner<'_>,
    all: bool,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Value {
    let automated = |target: &str| owner.lanes().iter().any(|lane| lane.target() == target);
    let native: Box<dyn Iterator<Item = _>> = match owner {
        ControlOwner::Track(track) => Box::new(project.automation_targets(track)),
        _ => Box::new(owner.bus_targets()),
    };
    let mut targets: Vec<_> = native
        .filter(|(target, _)| split_param_target(target).is_none())
        .map(|(target, control)| {
            let mut row = json!(control);
            row["automated"] = json!(automated(&target));
            row["target"] = json!(target);
            row
        })
        .collect();
    if all {
        targets.extend(project.control_blocks(owner).flat_map(|block| {
            block.kind().spec().params.iter().filter_map(|param| {
                let reason = block_automation_limit(block.kind(), param.name)?;
                let mut row = json!(param);
                row["target"] = json!(format!("{}.{}", block.id(), param.name));
                row["base"] = json!(block.value(param.name));
                row["reason"] = json!(reason);
                Some(row)
            })
        }));
    }
    for (_, id, sound) in project
        .clap_targets()
        .filter(|(strip, _, _)| *strip == owner.id())
    {
        let insert = (id != owner.id()).then_some(id);
        let source = source(owner, insert, sound);
        let with_insert = |mut row: Value| {
            if let Some(id) = insert {
                row["insert"] = json!(id);
            }
            if all {
                row["plugin"] = json!(sound.clap_id());
            }
            row
        };
        if let Ok(mut params) = plugin_params::parameters(&source, sound, live(source.id(), sound))
        {
            params.sort_unstable_by_key(|param| param.id);
            targets.extend(
                params
                    .iter()
                    .filter(|param| !param.flags.hidden && (all || plugin_params::eligible(param)))
                    .map(|param| {
                        let target = param_target(insert, param.id);
                        let mut row = if all {
                            plugin_params::row(param)
                        } else {
                            json!({"name": param.name, "module": param.module,
                                "min": param.min, "max": param.max, "default": param.default})
                        };
                        row["target"] = json!(target);
                        row["stepped"] = json!(param.flags.stepped);
                        row["automated"] = json!(automated(&target));
                        if !plugin_params::eligible(param) {
                            row["reason"] = json!(if param.flags.read_only {
                                "Plugin reports a read-only parameter"
                            } else {
                                "Plugin does not advertise automation for this parameter"
                            });
                        }
                        with_insert(row)
                    }),
            );
        } else {
            // Keep discovery useful when only the project's snapshots are available.
            targets.extend(owner.lanes().iter().filter_map(|lane| {
                let (owner, _) = split_param_target(lane.target())?;
                let param = lane
                    .param()
                    .filter(|param| owner == insert && param.plugin == sound.clap_id())?;
                Some(with_insert(json!({
                    "target": lane.target(), "name": param.name, "module": param.module,
                    "min": param.min, "max": param.max, "default": param.default,
                    "stepped": param.stepped, "automated": true,
                })))
            }));
        }
    }
    json!({"track": owner.id(), "targets": targets})
}

fn list<'a>(
    project: &Project,
    track: Option<&str>,
    target: Option<&str>,
    at: Option<Ticks>,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Result<Value, CommandError> {
    let row = |owner: ControlOwner<'_>| -> Result<Value, CommandError> {
        let target = match target {
            Some(target) if split_param_target(target).is_some() => {
                let mut target = target.to_owned();
                prepare_target(owner, &mut target, |id, sound| live(id, sound).cloned())?;
                Some(target)
            }
            target => target.map(str::to_owned),
        };
        let lanes: Vec<_> = owner
            .lanes()
            .iter()
            .filter(|lane| {
                target
                    .as_deref()
                    .is_none_or(|target| lane.target() == target)
            })
            .map(|lane| {
                let control = project.resolve_control(owner, lane.target());
                let mut data = if let Some(control) = control {
                    let mut data = json!(control);
                    data["status"] = json!(if lane.enabled() { "active" } else { "off" });
                    if let Some(beat) = at {
                        let value = lane.value_at(beat.beats(), control.scale);
                        data["value"] = json!(if control.stepped {
                            value.round()
                        } else {
                            value
                        });
                    }
                    data
                } else {
                    json!({"status": "unresolved", "unit": null, "min": null, "max": null,
                           "scale": null, "base": null, "value": null})
                };
                if let Some(param) = lane.param() {
                    data["name"] = json!(param.name);
                    data["module"] = json!(param.module);
                }
                data["target"] = json!(lane.target());
                data["enabled"] = json!(lane.enabled());
                data["points"] = json!(lane.points());
                data
            })
            .collect();
        Ok(json!({"id": owner.id(), "name": owner.name(), "lanes": lanes}))
    };
    let tracks = match track {
        Some(id) => vec![row(project.control_owner(id)?)?],
        None if target.is_some() => {
            return Err(CommandError::new(
                "track_required",
                "--target requires a mixer strip ID for automation list.",
                "Use fast-forward automation list <track|return|master> --target <target>.",
            ));
        }
        None => project
            .control_owners()
            .filter(|owner| matches!(owner, ControlOwner::Track(_)) || !owner.lanes().is_empty())
            .map(row)
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(json!({"tracks": tracks}))
}

/// Canonicalizes a parameter selector and supplies a descriptor only for a new lane.
pub(crate) fn prepare_target(
    strip: ControlOwner<'_>,
    target: &mut String,
    live: impl FnOnce(&str, &ClapSound) -> Option<StateHandle>,
) -> Result<Option<AutomationParam>, CommandError> {
    let Some((insert, selector)) = split_param_target(target) else {
        return Ok(None);
    };
    let owner = insert.unwrap_or_else(|| strip.id());
    let lookup = |error| plugin_params::lookup_error(owner, selector, error);
    // An explicit ID can refer to a saved lane without the catalog, even to
    // clear a stale lane. Point edits still require it to resolve for this plugin.
    if !selector.is_empty() && selector.bytes().all(|byte| byte.is_ascii_digit()) {
        let id = selector
            .parse::<u32>()
            .map_err(|_overflow| lookup(ParamLookup::Unknown))?;
        let canonical = param_target(insert, id);
        if strip.lanes().iter().any(|lane| lane.target() == canonical) {
            *target = canonical;
            return Ok(None);
        }
    }
    let sound = strip.clap(insert).ok_or_else(|| {
        if let (None, ControlOwner::Track(track)) = (insert, strip)
            && let Err(error) = Target::Track(track).require_sound()
        {
            return error;
        }
        CommandError::new(
            "unknown_target",
            format!("{} has no CLAP assignment at {owner}.", strip.id()),
            "Use automation targets to find controls on this mixer strip.",
        )
    })?;
    let source = source(strip, insert, sound);
    let plugin = sound.clap_id();
    let params = plugin_params::read(&source, sound, live(owner, sound).as_ref())?;
    let param = find_param(&params, selector).map_err(lookup)?;
    if !plugin_params::eligible(param) {
        return Err(CommandError::new(
            "param_not_automatable",
            format!("{owner}: CLAP parameter {selector:?} is not automatable."),
            "Use automation targets to find visible, writable automation controls.",
        ));
    }
    let descriptor = AutomationParam {
        plugin: plugin.to_owned(),
        name: param.name.clone(),
        module: param.module.clone(),
        min: param.min,
        max: param.max,
        default: param.default,
        stepped: param.flags.stepped,
    };
    *target = param_target(insert, param.id);
    Ok(Some(descriptor))
}

fn source<'a>(
    owner: ControlOwner<'a>,
    insert: Option<&'a str>,
    sound: &'a ClapSound,
) -> Target<'a> {
    match (owner, insert) {
        (ControlOwner::Track(track), None) => Target::Track(track),
        (_, Some(id)) => Target::Effect {
            id,
            owner: (owner.kind(), owner.id()),
            sound,
        },
        _ => unreachable!("only tracks host instruments"),
    }
}

fn param_target(insert: Option<&str>, id: u32) -> String {
    match insert {
        Some(insert) => format!("{insert}.param:{id}"),
        None => format!("param:{id}"),
    }
}
