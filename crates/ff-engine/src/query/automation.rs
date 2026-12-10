use ff_clap::{ParamLookup, StateHandle, find_param};
use ff_core::{
    AutomationParam, ClapSound, Command, CommandError, InsertEffect, Project, Ticks, Track,
    split_param_target,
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
        Command::AutomationTargets { track } => project
            .track(track)
            .map(|track| targets(project, track, live))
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
    track: &Track,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Value {
    let automated = |target: &str| {
        track
            .automation()
            .iter()
            .any(|lane| lane.target() == target)
    };
    let mut targets: Vec<_> = project
        .automation_targets(track)
        .filter(|(target, _)| split_param_target(target).is_none())
        .map(|(target, control)| {
            let mut row = json!(control);
            row["automated"] = json!(automated(&target));
            row["target"] = json!(target);
            row
        })
        .collect();
    let instruments = track
        .clap_sound()
        .map(|sound| (None, Target::Track(track), sound));
    let inserts = track.inserts().iter().filter_map(|insert| {
        let InsertEffect::Clap(sound) = insert.effect() else {
            return None;
        };
        let id = insert.id();
        Some((Some(id), insert_source(track, id, sound), sound))
    });
    for (insert, source, sound) in instruments.into_iter().chain(inserts) {
        let with_insert = |mut row: Value| {
            if let Some(id) = insert {
                row["insert"] = json!(id);
            }
            row
        };
        if let Ok(mut params) = plugin_params::parameters(&source, sound, live(source.id(), sound))
        {
            params.sort_unstable_by_key(|param| param.id);
            targets.extend(
                params
                    .iter()
                    .filter(|param| plugin_params::eligible(param))
                    .map(|param| {
                        let target = param_target(insert, param.id);
                        with_insert(json!({
                            "target": target, "name": param.name, "module": param.module,
                            "min": param.min, "max": param.max, "default": param.default,
                            "stepped": param.flags.stepped, "automated": automated(&target),
                        }))
                    }),
            );
        } else {
            // Keep discovery useful when only the project's snapshots are available.
            targets.extend(track.automation().iter().filter_map(|lane| {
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
    json!({"track": track.id(), "targets": targets})
}

fn list<'a>(
    project: &Project,
    track: Option<&str>,
    target: Option<&str>,
    at: Option<Ticks>,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Result<Value, CommandError> {
    let row = |track: &Track| -> Result<Value, CommandError> {
        let target = match target {
            Some(target) if split_param_target(target).is_some() => {
                let mut target = target.to_owned();
                prepare_target(track, &mut target, |id, sound| live(id, sound).cloned())?;
                Some(target)
            }
            target => target.map(str::to_owned),
        };
        let lanes: Vec<_> = track
            .automation()
            .iter()
            .filter(|lane| {
                target
                    .as_deref()
                    .is_none_or(|target| lane.target() == target)
            })
            .map(|lane| {
                let control = project.resolve_automation_target(track, lane.target());
                let mut data = if let Some(control) = control {
                    let mut data = json!(control);
                    data["status"] = json!(if lane.enabled() { "active" } else { "off" });
                    if let Some(beat) = at {
                        data["value"] = json!(lane.value_at(beat.beats(), control.scale));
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
        Ok(json!({"id": track.id(), "name": track.name(), "lanes": lanes}))
    };
    let tracks = match track {
        Some(id) => vec![row(project.track(id)?)?],
        None if target.is_some() => {
            return Err(CommandError::new(
                "track_required",
                "--target requires a track for automation list.",
                "Use fast-forward automation list <track> --target <target>.",
            ));
        }
        None => project
            .tracks()
            .iter()
            .map(|track| row(track))
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(json!({"tracks": tracks}))
}

/// Canonicalizes a parameter selector and supplies a descriptor only for a new lane.
pub(crate) fn prepare_target(
    track: &Track,
    target: &mut String,
    live: impl FnOnce(&str, &ClapSound) -> Option<StateHandle>,
) -> Result<Option<AutomationParam>, CommandError> {
    let Some((insert, selector)) = split_param_target(target) else {
        return Ok(None);
    };
    let owner = insert.unwrap_or_else(|| track.id());
    let lookup = |error| plugin_params::lookup_error(owner, selector, error);
    // An explicit ID can refer to a saved lane without the catalog, even to
    // clear a stale lane. Point edits still require it to resolve for this plugin.
    if !selector.is_empty() && selector.bytes().all(|byte| byte.is_ascii_digit()) {
        let id = selector
            .parse::<u32>()
            .map_err(|_overflow| lookup(ParamLookup::Unknown))?;
        let canonical = param_target(insert, id);
        if track
            .automation()
            .iter()
            .any(|lane| lane.target() == canonical)
        {
            *target = canonical;
            return Ok(None);
        }
    }
    let source = if let Some(id) = insert {
        let sound = track.clap_insert(id).ok_or_else(|| {
            CommandError::new(
                "unknown_target",
                format!("{} has no CLAP insert {id}.", track.id()),
                "Use automation targets to find controls on this track.",
            )
        })?;
        insert_source(track, id, sound)
    } else {
        Target::Track(track)
    };
    let sound = source.require_sound()?;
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

fn insert_source<'a>(track: &'a Track, id: &'a str, sound: &'a ClapSound) -> Target<'a> {
    Target::Effect {
        id,
        owner: ("track", track.id()),
        sound,
    }
}

fn param_target(insert: Option<&str>, id: u32) -> String {
    match insert {
        Some(insert) => format!("{insert}.param:{id}"),
        None => format!("param:{id}"),
    }
}
