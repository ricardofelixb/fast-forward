use ff_clap::{ParamLookup, StateHandle, find_param};
use ff_core::{AutomationParam, Command, CommandError, Project, Ticks, Track};
use serde_json::{Value, json};

use super::{plugin_params, plugin_target::Target};
use crate::RequestError;

pub(super) fn execute<'a>(
    project: &Project,
    command: &Command,
    live: impl Fn(&Track) -> Option<&'a StateHandle>,
) -> Option<Result<Value, RequestError>> {
    Some(match command {
        Command::AutomationTargets { track } => project
            .track(track)
            .map(|track| targets(project, track, live(track)))
            .map_err(Into::into),
        Command::AutomationList { track, target, at } => (|| {
            command.validate()?;
            list(project, track.as_deref(), target.as_deref(), *at, live).map_err(Into::into)
        })(),
        _ => return None,
    })
}

fn targets(project: &Project, track: &Track, live: Option<&StateHandle>) -> Value {
    let automated = |target: &str| {
        track
            .automation()
            .iter()
            .any(|lane| lane.target() == target)
    };
    let mut targets: Vec<_> = project
        .automation_targets(track)
        .filter(|(target, _)| !target.starts_with("param:"))
        .map(|(target, control)| {
            let mut row = json!(control);
            row["automated"] = json!(automated(&target));
            row["target"] = json!(target);
            row
        })
        .collect();
    if let Some(sound) = track.clap_sound() {
        let plugin = sound.clap_id();
        if let Ok(mut params) = plugin_params::parameters(&Target::Track(track), sound, live) {
            params.sort_unstable_by_key(|param| param.id);
            targets.extend(
                params
                    .iter()
                    .filter(|param| plugin_params::eligible(param))
                    .map(|param| {
                        let target = format!("param:{}", param.id);
                        json!({
                            "target": target, "name": param.name, "module": param.module,
                            "min": param.min, "max": param.max, "default": param.default,
                            "stepped": param.flags.stepped, "automated": automated(&target),
                        })
                    }),
            );
        } else {
            // Keep discovery useful when only the project's snapshots are available.
            targets.extend(track.automation().iter().filter_map(|lane| {
                let param = lane.param().filter(|param| param.plugin == plugin)?;
                Some(json!({
                    "target": lane.target(), "name": param.name, "module": param.module,
                    "min": param.min, "max": param.max, "default": param.default,
                    "stepped": param.stepped, "automated": true,
                }))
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
    live: impl Fn(&Track) -> Option<&'a StateHandle>,
) -> Result<Value, CommandError> {
    let row = |track: &Track| -> Result<Value, CommandError> {
        let target = match target {
            Some(target) if target.starts_with("param:") => {
                let mut target = target.to_owned();
                prepare_target(track, &mut target, || live(track).cloned())?;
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
    live: impl FnOnce() -> Option<StateHandle>,
) -> Result<Option<AutomationParam>, CommandError> {
    let Some(selector) = target.strip_prefix("param:") else {
        return Ok(None);
    };
    let lookup = |error| plugin_params::lookup_error(track.id(), selector, error);
    // An explicit ID can refer to a saved lane without the catalog, even to
    // clear a stale lane. Point edits still require it to resolve for this plugin.
    if !selector.is_empty() && selector.bytes().all(|byte| byte.is_ascii_digit()) {
        let id = selector
            .parse::<u32>()
            .map_err(|_overflow| lookup(ParamLookup::Unknown))?;
        let canonical = format!("param:{id}");
        if track
            .automation()
            .iter()
            .any(|lane| lane.target() == canonical)
        {
            *target = canonical;
            return Ok(None);
        }
    }
    let source = Target::Track(track);
    let sound = source.require_sound()?;
    let plugin = sound.clap_id();
    let params = plugin_params::read(&source, sound, live().as_ref())?;
    let param = find_param(&params, selector).map_err(lookup)?;
    if !plugin_params::eligible(param) {
        return Err(CommandError::new(
            "param_not_automatable",
            format!(
                "{}: CLAP parameter {selector:?} is not automatable.",
                track.id()
            ),
            "Use automation targets to find visible, writable automation controls.",
        ));
    }
    *target = format!("param:{}", param.id);
    Ok(Some(AutomationParam {
        plugin: plugin.to_owned(),
        name: param.name.clone(),
        module: param.module.clone(),
        min: param.min,
        max: param.max,
        default: param.default,
        stepped: param.flags.stepped,
    }))
}
