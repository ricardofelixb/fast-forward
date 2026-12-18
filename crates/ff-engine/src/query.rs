//! Commands that can run on an immutable project snapshot.

pub(crate) mod automation;
mod fundamental;
pub(crate) mod listen;
pub mod overview;
pub(crate) mod plugin_params;
pub(crate) mod plugin_target;
mod scale;

use std::{collections::BTreeMap, fs, io, path::Path};

use anyhow::{Context, Result, bail};
use ff_clap::StateHandle;
use ff_core::{
    CatalogFilter, CatalogId, CatalogOrigin, CatalogPayload, ClapSound, Command, CommandError,
    FileError, InsertEffect, Kind, Kit, LIBRARY_PREFIX, ParamSpec, ParamType, Project,
    ReturnEffect, Ticks, Track, TrackKind, block_catalog, registry,
};
use ff_dsp::{
    AudioPool, ClashReading, MeterReading, Render, SAMPLE_RATE, SpectrumReading, StripLevel,
    TempoEstimate, compare_windows, estimate_tempo,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use self::fundamental::pitch_summary;
pub use self::listen::{listen_live_only, ordered_listen};
use self::plugin_target::Target;
pub use self::scale::{scale_match_summary, scale_summary};

pub use ff_dsp::{Comparison, Louder, Measurement, SmallSpeakerMeasurement};

pub use crate::query_wav::WavReport;
use crate::{
    media,
    query_wav::{self, Options},
    sound_library::{self, Library},
};

/// Audio measurement for the requested range and mix, track, kit pad or return.
#[derive(Debug, Deserialize, Serialize)]
pub struct MeasureReport {
    /// Track ID, return ID, `mix`, or track ID with the kit pad's note and label.
    pub scope: String,
    /// Start in beats.
    pub from: f64,
    /// End in beats.
    pub to: f64,
    /// Levels, brightness, stereo compatibility, and small-speaker balance.
    #[serde(flatten)]
    pub measurement: Measurement,
}

/// Third-octave levels for the requested range and mix, track, kit pad or return.
#[derive(Debug, Deserialize, Serialize)]
pub struct SpectrumReport {
    /// Track ID, return ID, `mix`, or track ID with the kit pad's note and label.
    pub scope: String,
    /// Start in beats.
    pub from: f64,
    /// End in beats.
    pub to: f64,
    /// Band levels and the full-band reference.
    #[serde(flatten)]
    pub reading: SpectrumReading,
}

/// Simultaneous frequency ranges for a track and another track or the rest of the mix.
#[derive(Debug, Deserialize, Serialize)]
pub struct ClashReport {
    /// First source, always an isolated track.
    pub a: Source,
    /// Second source, either an isolated track or the rest of the mix.
    pub b: Source,
    /// Start in beats.
    pub from: f64,
    /// End in beats, without any tail.
    pub to: f64,
    /// Clashing ranges and individual band readings.
    #[serde(flatten)]
    pub reading: ClashReading,
}

/// A track ID and how it was used for a clash render.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Source {
    /// Rendered this track in isolation.
    Track {
        /// The isolated track.
        track: String,
    },
    /// Rendered the rest of the mix before the master.
    Rest {
        /// The track omitted from the mix.
        track: String,
    },
}

/// Audio measurement at a file's native sample rate.
#[derive(Debug, Deserialize, Serialize)]
pub struct AudioMeasureReport {
    /// File name without its directory.
    pub file: String,
    /// Native sample rate in Hz.
    pub rate: u32,
    /// Start in seconds, rounded to a sample frame.
    pub from: f64,
    /// End in seconds, rounded to a sample frame.
    pub to: f64,
    /// Levels, brightness, stereo compatibility, and small-speaker balance.
    #[serde(flatten)]
    pub measurement: Measurement,
}

/// Tempo analysis and source duration for a decoded audio file.
#[derive(Debug, Deserialize, Serialize)]
pub struct TempoReport {
    /// File name without its directory.
    pub file: String,
    /// Duration in seconds.
    pub seconds: f64,
    /// Estimated pulse and first transient.
    #[serde(flatten)]
    pub estimate: TempoEstimate,
    /// Duration in estimated beats, if a pulse was found.
    pub beats: Option<f64>,
}

fn audio_list(project: &Project, dir: Option<&Path>) -> Value {
    let files: Vec<_> = media::references(project)
        .into_iter()
        .map(|(file, used_by)| {
            let (status, seconds) = dir.map_or(("missing", None), |dir| {
                let path = dir.join(file);
                match fs::metadata(&path) {
                    Ok(meta) if meta.is_file() => match media::probe(&path) {
                        Ok(info) => ("ok", Some(info.seconds)),
                        Err(_) => ("unreadable", None),
                    },
                    Err(error) if error.kind() == io::ErrorKind::NotFound => ("missing", None),
                    _ => ("unreadable", None),
                }
            });
            json!({"file": file, "status": status, "seconds": seconds, "used_by": used_by})
        })
        .collect();
    json!({"files": files})
}

fn mixer(project: &Project) -> Value {
    let tracks: Vec<_> = project
        .tracks()
        .iter()
        .map(|track| {
            json!({
                "id": track.id(), "name": track.name(), "volume_db": track.volume_db(),
                "pan": track.pan(), "muted": track.muted(), "soloed": track.soloed(),
                "audible": project.audible(track), "sends": track.sends(),
            })
        })
        .collect();
    let effects = |chain: &[ReturnEffect]| -> Vec<Value> {
        chain
            .iter()
            .map(|effect| match effect.clap() {
                Some(sound) => clap_effect_row(effect.id(), effect.bypassed(), sound),
                None => json!(effect),
            })
            .collect()
    };
    let returns: Vec<_> = project
        .returns()
        .iter()
        .map(|ret| {
            json!({
                "id": ret.id(), "name": ret.name(), "volume_db": ret.volume_db(),
                "pan": ret.pan(), "muted": ret.muted(), "effects": effects(ret.effects()),
            })
        })
        .collect();
    let master = project.master();
    json!({"master": {
        "volume_db": master.volume_db, "limiter": master.limiter,
        "limiter_gain_db": master.limiter_gain_db, "effects": effects(master.effects()),
    }, "tracks": tracks, "returns": returns})
}

fn state(project: &Project, revision: u64) -> Result<Value> {
    let mut json = Vec::new();
    project.write_json(&mut json, Some(revision))?;
    Ok(serde_json::from_slice(&json)?)
}

fn track_list(project: &Project) -> Value {
    let tracks: Vec<_> = project
        .tracks()
        .iter()
        .map(|track| {
            let mut row = json!({
                "id": track.id(), "name": track.name(), "kind": track.kind(), "volume_db": track.volume_db(),
                "muted": track.muted(), "pan": track.pan(), "soloed": track.soloed(),
                "audible": project.audible(track), "clips": track.clips().len(), "notes": track.note_count(),
            });
            if let Some(clap_id) = track.clap_id() {
                row["patch"] = json!({"clap_id": clap_id});
            } else if track.kind() == TrackKind::Notes {
                row["patch"] = json!(track.patch());
            }
            if let Some(channel) = track.input_channel() {
                row["input_channel"] = json!(channel);
            }
            row
        })
        .collect();
    json!({"tracks": tracks})
}

fn insert_list(track: &Track) -> Value {
    let inserts: Vec<_> = track
        .inserts()
        .iter()
        .map(|insert| match insert.effect() {
            InsertEffect::Clap(sound) => clap_effect_row(insert.id(), insert.bypassed(), sound),
            InsertEffect::Eq { .. } | InsertEffect::Compressor { .. } => json!(insert),
        })
        .collect();
    json!({"track": track.id(), "inserts": inserts})
}

fn clap_effect_row(id: &str, bypassed: bool, sound: &ClapSound) -> Value {
    json!({
        "id": id, "kind": "clap", "bypassed": bypassed,
        "plugin": sound.clap_id(), "state_bytes": sound.state().map_or(0, |bytes| bytes.len()),
    })
}

pub(crate) fn meters(reading: &MeterReading) -> Value {
    let round = |db: f64| {
        let rounded = (db * 10.0).round() / 10.0;
        if rounded.is_sign_negative() && rounded > -0.05 {
            0.0
        } else {
            rounded
        }
    };
    let dbfs = |peak: f32| (peak > 0.0).then(|| round(20.0 * f64::from(peak).log10()));
    let levels = |strip: &StripLevel| {
        let inserts: Vec<_> = strip
            .stages
            .iter()
            .map(|stage| {
                json!({
                    "insert": stage.id,
                    "peak": dbfs(stage.left.max(stage.right)),
                    "reduction_db": stage.reduction_db.map(|db| round(f64::from(db))),
                })
            })
            .collect();
        json!({
            "peak_dbfs": dbfs(strip.left.max(strip.right)),
            "left_dbfs": dbfs(strip.left),
            "right_dbfs": dbfs(strip.right),
            "chain_input": dbfs(strip.chain_input[0].max(strip.chain_input[1])),
            "inserts": inserts,
        })
    };
    let strips: Vec<_> = reading
        .strips
        .iter()
        .map(|strip| {
            let mut row = levels(strip);
            row["id"] = json!(strip.id);
            row
        })
        .collect();
    let mut master = levels(&reading.master);
    master["reduction_db"] = json!(round(f64::from(reading.reduction_db)));
    json!({"strips": strips, "master": master})
}

/// Queries that can be answered without asking the live owner for plugin metadata.
pub(crate) fn handles(command: &Command) -> bool {
    matches!(
        command,
        Command::Commands
            | Command::Skill { .. }
            | Command::Blocks
            | Command::AudioInfo { .. }
            | Command::AudioMeasure { .. }
            | Command::AudioTempo { .. }
            | Command::AudioScale { .. }
            | Command::AudioFundamental { .. }
            | Command::AudioCompare { .. }
            | Command::AudioList
            | Command::ProjectNew { .. }
            | Command::State
            | Command::Mixer
            | Command::AutomationList { target: None, .. }
            | Command::TrackList
            | Command::InsertList { .. }
            | Command::ClipList { .. }
            | Command::NoteList { .. }
            | Command::ScaleCheck { .. }
            | Command::ScaleDetect { .. }
            | Command::TuneDetect { .. }
            | Command::ScaleReport
            | Command::PatchList { .. }
            | Command::PatchShow { .. }
            | Command::PluginList { .. }
            | Command::PluginPresetList { .. }
            | Command::PluginPresetFolderSet { .. }
            | Command::PluginPresetFolderRemove { .. }
            | Command::PluginPresetFolderList
            | Command::KitList
            | Command::KitShow { .. }
            | Command::KitExport { .. }
            | Command::PatchExport { .. }
            | Command::Measure { .. }
            | Command::Spectrum { .. }
            | Command::Clash { .. }
            | Command::Overview { .. }
            | Command::Render { .. }
            | Command::Listen { .. }
    )
}

pub(crate) fn parameter_query<'a>(
    project: &Project,
    command: &Command,
    live: impl Fn(&str, &ClapSound) -> Option<&'a StateHandle>,
) -> Option<Result<Value, crate::RequestError>> {
    plugin_params::execute(project, command, &live)
        .or_else(|| automation::execute(project, command, live))
}

/// Executes a query, export or render without mutating the project.
///
/// # Errors
/// Returns an error for invalid arguments, unsupported commands or failed I/O.
pub fn execute(
    project: &Project,
    path: Option<&Path>,
    revision: u64,
    command: &Command,
) -> Result<Value> {
    if let Some(reply) = standalone(command).or_else(|| sound_export(project, command)) {
        return reply;
    }
    if let Some(reply) = parameter_query(project, command, |_, _| None) {
        return Ok(reply?);
    }
    Ok(match command {
        Command::Commands => command_catalog(),
        Command::Blocks => json!(block_catalog()),
        Command::AudioCompare { a, b, window, from } => {
            command.validate()?;
            audio_compare(Path::new(a), Path::new(b), project.tempo(), *window, *from)?
        }
        Command::AudioList => audio_list(project, path.and_then(Path::parent)),
        Command::ProjectNew { file } => {
            create_project(Path::new(file))?;
            json!({"project": file})
        }
        Command::State => state(project, revision)?,
        Command::Mixer => mixer(project),
        Command::ScaleCheck { track } => scale::check(project, track.as_deref())?,
        Command::ScaleDetect { target } => scale::detect(project, path, target)?,
        Command::TuneDetect { target, pad } => fundamental::detect(project, path, target, *pad)?,
        Command::ScaleReport => scale::report(project, path)?,
        Command::TrackList => track_list(project),
        Command::InsertList { track } => insert_list(project.track(track)?),
        Command::ClipList { track } => {
            let folder = path.and_then(Path::parent);
            let missing = media::missing_audio(project, |file| {
                folder.is_some_and(|dir| media::decodable(&dir.join(file)))
            });
            clip_list(project, track.as_deref(), |file| missing.contains_key(file))?
        }
        Command::NoteList { track, from, to } => {
            json!({"notes": project.notes_in(track, *from, *to)?.collect::<Vec<_>>()})
        }
        Command::PatchList {
            category,
            kind,
            origin,
            search,
        } => patch_list(
            project,
            CatalogFilter {
                category: category.as_deref(),
                kind: *kind,
                origin: *origin,
                search: search.as_deref(),
            },
        )?,
        Command::PatchShow { patch } => patch_show(project, patch)?,
        Command::PluginInfo { target } => plugin_target::offline_info(project, target)?,
        Command::PluginPresetList {
            target,
            find,
            no_wait,
        } => plugin_presets(
            &Target::resolve(project, target)?,
            find.as_deref(),
            *no_wait,
        )?,
        Command::KitList => kit_list(project)?,
        Command::KitShow { kit } => kit_show(project, kit)?,
        other => return render_query(project, path, other),
    })
}

fn render_query(project: &Project, path: Option<&Path>, command: &Command) -> Result<Value> {
    Ok(match command {
        Command::Measure {
            track,
            pad,
            ret,
            from,
            to,
            tail,
        }
        | Command::Spectrum {
            track,
            pad,
            ret,
            from,
            to,
            tail,
        } => {
            command.validate()?;
            let (render, scope) = scoped_render(
                project,
                path,
                (track.as_deref(), pad.as_deref(), ret.as_deref()),
                from.unwrap_or(Ticks::ZERO),
                *to,
                *tail,
            )?;
            let (from, to) = render.beat_range();
            if matches!(command, Command::Spectrum { .. }) {
                json!(SpectrumReport {
                    scope,
                    from,
                    to,
                    reading: render.try_spectrum()?,
                })
            } else {
                json!(MeasureReport {
                    scope,
                    from,
                    to,
                    measurement: render.try_measure()?,
                })
            }
        }
        Command::Overview { from, to } => {
            command.validate()?;
            json!(overview::read(
                project,
                path,
                from.unwrap_or(Ticks::ZERO),
                *to
            )?)
        }
        Command::Clash {
            track,
            other,
            from,
            to,
        } => {
            command.validate()?;
            json!(clash(
                project,
                path,
                track,
                other.as_deref(),
                from.unwrap_or(Ticks::ZERO),
                *to
            )?)
        }
        Command::Listen { .. } => listen::read(project, path, command, None)?,
        Command::Render {
            file,
            from,
            to,
            tail,
            rate,
            bits,
        } => json!(render_wav(
            project,
            path,
            file,
            Options {
                from: from.unwrap_or(Ticks::ZERO),
                to: *to,
                tail: *tail,
                rate: rate.parse()?,
                bits: bits.clone(),
            },
        )?),
        other => bail!("{} does not run on a project snapshot.", other.spec().name),
    })
}

/// Dispatches commands that do not need a project or session.
#[must_use]
pub fn standalone(command: &Command) -> Option<Result<Value>> {
    Some(match command {
        Command::AudioInfo { file } => audio_info(Path::new(file)),
        Command::AudioMeasure { file, from, to } => audio_measure(Path::new(file), *from, *to),
        Command::AudioTempo { file, near } => command
            .validate()
            .map_err(Into::into)
            .and_then(|()| audio_tempo(Path::new(file), *near).map(|report| json!(report))),
        Command::AudioScale { file } => audio_scale(Path::new(file)),
        Command::AudioFundamental { file } => {
            fundamental::file(Path::new(file)).map_err(Into::into)
        }
        Command::PluginList { kind } => command
            .validate()
            .map_err(Into::into)
            .and_then(|()| plugin_list(kind.as_deref())),
        Command::PluginPresetFolderSet { plugin, folder } => {
            crate::preset_folders::set(plugin, Path::new(folder))
        }
        Command::PluginPresetFolderRemove { plugin } => crate::preset_folders::remove(plugin),
        Command::PluginPresetFolderList => return Some(Ok(crate::preset_folders::list())),
        _ => return None,
    })
}

fn plugin_list(kind: Option<&str>) -> Result<Value> {
    let plugins: Vec<_> = ff_clap::installed_plugins()?
        .into_iter()
        .filter_map(|plugin| {
            let kinds = plugin.kinds();
            kind.is_none_or(|kind| kinds.contains(&kind)).then(|| {
                json!({"id": plugin.id, "name": plugin.name, "vendor": plugin.vendor, "kinds": kinds})
            })
        })
        .collect();
    Ok(json!({"plugins": plugins}))
}

fn plugin_presets(target: &Target<'_>, find: Option<&str>, no_wait: bool) -> Result<Value> {
    use crate::preset_folders;
    use ff_clap::{PresetSource, PresetStatus};

    let plugin = target.require_sound()?.clap_id();
    let (status, warning) = preset_folders::index(plugin, no_wait);
    let status = status.map_err(|error| target.unavailable(plugin, error))?;
    let mut presets = Vec::new();
    let supported = !matches!(status, PresetStatus::Unsupported);
    let complete = !matches!(status, PresetStatus::Pending(_));
    let folder = match &status {
        PresetStatus::Unsupported => None,
        PresetStatus::Pending(folder) => folder.as_deref(),
        PresetStatus::Complete(index) => index.folder.as_deref(),
    };
    let mut skipped = 0;
    if let PresetStatus::Complete(index) = &status {
        skipped = index.skipped;
        let find = find.map(str::to_lowercase);
        for preset in &index.presets {
            if let Some(find) = &find {
                let fields: Vec<_> = [&preset.name, &preset.category, &preset.collection]
                    .into_iter()
                    .chain(&preset.features)
                    .map(|field| field.to_lowercase())
                    .collect();
                if !find
                    .split_whitespace()
                    .all(|term| fields.iter().any(|field| field.contains(term)))
                {
                    continue;
                }
            }
            let (source, location) = match preset.source {
                PresetSource::Discovery => ("discovery", preset.location.label()),
                PresetSource::Folder => ("folder", "file".into()),
            };
            presets.push(
                json!({"name": preset.name, "ref": preset.reference, "category": preset.category,
                "collection": preset.collection, "location": location, "features": preset.features,
                "factory": preset.factory, "user": preset.user, "source": source}),
            );
        }
    }
    let reply = target.reply(
        plugin,
        json!({"supported": supported, "complete": complete,
        "skipped": skipped, "folder": folder, "presets": presets}),
    );
    Ok(preset_folders::with_warning(reply, warning))
}

/// Reports native audio metadata without requiring a project.
///
/// # Errors
/// Returns an error if the audio file cannot be read or is unsupported.
pub fn audio_info(file: &Path) -> Result<Value> {
    Ok(json!(media::probe(file).map_err(CommandError::from)?))
}

/// Measures a range in seconds at the file's native sample rate. An omitted end
/// measures through the end of the file.
///
/// # Errors
/// Returns an error if decoding fails or the range is empty or outside the file.
fn audio_measure(file: &Path, from: f64, to: Option<f64>) -> Result<Value> {
    let pcm = media::decode(file).map_err(CommandError::from)?;
    let duration = pcm.seconds();
    let to = to.unwrap_or(duration);
    let start = ff_dsp::frames(from, pcm.rate);
    let end = ff_dsp::frames(to, pcm.rate);
    let Some(frames) = pcm
        .frames
        .get(start..end)
        .filter(|frames| !frames.is_empty() && (0.0..to).contains(&from) && to <= duration)
    else {
        return Err(CommandError::new(
            "invalid_argument",
            format!("audio measure: range must select at least one frame within the {duration:.3} s file."),
            "Pass --from and --to in seconds, or omit them to measure the whole file.",
        )
        .into());
    };
    let rate = f64::from(pcm.rate);
    Ok(json!(AudioMeasureReport {
        file: media::file_name(file).into_owned(),
        rate: pcm.rate,
        from: start as f64 / rate,
        to: end as f64 / rate,
        measurement: ff_dsp::measure(frames.as_flattened(), pcm.rate),
    }))
}

/// Estimates an audio file's pulse without requiring a project.
///
/// # Errors
/// Returns an error if the audio file cannot be decoded.
pub fn audio_tempo(file: &Path, near: Option<f64>) -> Result<TempoReport> {
    let pcm = media::decode(file).map_err(CommandError::from)?;
    let seconds = pcm.seconds();
    let estimate = estimate_tempo(&pcm.frames, pcm.rate, near);
    Ok(TempoReport {
        file: media::file_name(file).into_owned(),
        seconds,
        beats: estimate.bpm.map(|bpm| seconds * bpm / 60.0),
        estimate,
    })
}

fn audio_scale(file: &Path) -> Result<Value> {
    let pcm = media::decode(file).map_err(CommandError::from)?;
    let chroma = ff_dsp::chroma(&pcm.frames, pcm.rate);
    let estimate = chroma
        .as_ref()
        .and_then(|chroma| ff_dsp::estimate_key(&chroma.bins));
    let mut report = scale::key_fields(estimate.as_ref());
    report["file"] = json!(media::file_name(file));
    report["seconds"] = json!(pcm.seconds());
    report["tuning_cents"] = json!(chroma.as_ref().map(media::analysis::tuning_cents));
    if let Some(chroma) = chroma {
        report["chroma"] = json!(chroma.bins);
    }
    Ok(report)
}

fn audio_compare(a: &Path, b: &Path, tempo: f64, window: f64, from: f64) -> Result<Value> {
    let pcm_a = media::decode(a).map_err(CommandError::from)?;
    let pcm_b = media::decode(b).map_err(CommandError::from)?;
    if pcm_a.rate != pcm_b.rate {
        return Err(CommandError::new(
            "compare_mismatch",
            format!(
                "sample rates differ: {} Hz and {} Hz.",
                pcm_a.rate, pcm_b.rate
            ),
            "Render both files with the same --rate.",
        )
        .into());
    }
    let rate = pcm_a.rate;
    let mut comparison = compare_windows(&pcm_a.frames, &pcm_b.frames, rate, tempo, window, from);
    // Adding positive zero keeps tiny negative changes from printing as -0.0.
    let round = |db: f64| (db * 100.0).round() / 100.0 + 0.0;
    for row in &mut comparison.changed {
        row.a_rms_dbfs = row.a_rms_dbfs.map(round);
        row.b_rms_dbfs = row.b_rms_dbfs.map(round);
        row.level_change_db = row.level_change_db.map(round);
        row.residual_dbfs = round(row.residual_dbfs);
    }
    Ok(json!({
        "a": media::file_name(a), "b": media::file_name(b), "rate": rate,
        "tempo": tempo, "window": window, "seconds_a": pcm_a.seconds(), "seconds_b": pcm_b.seconds(),
        "identical": comparison.identical, "windows": comparison.windows, "changed": comparison.changed,
    }))
}

fn clash(
    project: &Project,
    path: Option<&Path>,
    track: &str,
    other: Option<&str>,
    from: Ticks,
    to: Option<Ticks>,
) -> Result<ClashReport> {
    project.track(track)?;
    let (rest, b) = if let Some(other) = other {
        project.track(other)?;
        (
            None,
            Source::Track {
                track: other.into(),
            },
        )
    } else {
        (
            Some(project.mix_without_track(track)?),
            Source::Rest {
                track: track.into(),
            },
        )
    };
    let pool = render_pool(project, path, SAMPLE_RATE)?;
    let render = |project, track| {
        Render::with_audio(project, &pool, track, from, to, Some(0.0), SAMPLE_RATE)?
            .prepare_plugins()
    };
    let a_render = render(project, Some(track))?;
    let b_render = render(rest.as_ref().unwrap_or(project), other)?;
    let (from, a_end) = a_render.beat_range();
    Ok(ClashReport {
        a: Source::Track {
            track: track.into(),
        },
        b,
        from,
        to: a_end.max(b_render.beat_range().1),
        reading: a_render.try_clash(b_render)?,
    })
}

pub(crate) fn mix_lufs(
    project: &Project,
    path: Option<&Path>,
    from: Ticks,
    to: Ticks,
    current: impl Fn() -> bool,
) -> Option<f64> {
    if !current() {
        return None;
    }
    let (render, _) =
        scoped_render(project, path, (None, None, None), from, Some(to), Some(0.0)).ok()?;
    // The measurement leaves LUFS unset for silence or clips under 400 ms.
    render
        .try_measure_while(current)
        .ok()?
        .lufs
        .filter(|lufs| lufs.is_finite())
}

fn scoped_render(
    project: &Project,
    path: Option<&Path>,
    scope: (Option<&str>, Option<&str>, Option<&str>),
    from: Ticks,
    to: Option<Ticks>,
    tail: Option<f64>,
) -> Result<(Render, String)> {
    let pool = render_pool(project, path, SAMPLE_RATE)?;
    scoped_render_in(project, &pool, scope, from, to, tail)
}

fn scoped_render_in(
    project: &Project,
    pool: &AudioPool,
    (track, pad, ret): (Option<&str>, Option<&str>, Option<&str>),
    from: Ticks,
    to: Option<Ticks>,
    tail: Option<f64>,
) -> Result<(Render, String)> {
    let (render, scope) = match (track, pad, ret) {
        (Some(id), Some(selector), None) => {
            let track = project.note_track(id)?;
            let reference = track.patch().ok_or_else(|| {
                CommandError::new(
                    "not_a_kit",
                    format!("{id} uses a CLAP instrument, not a kit."),
                    "Measure the whole track without --pad.",
                )
            })?;
            let (kit, _) = project.resolve_kit(reference)?;
            let pad = kit.pad(selector)?;
            let render = Render::pad_with_audio(project, pool, track, pad.note, from, to, tail)?;
            (
                render,
                format!("{id} pad {} ({})", pad.note.midi(), pad.label),
            )
        }
        (_, _, Some(ret)) => (
            Render::return_with_audio(project, pool, ret, from, to, tail, SAMPLE_RATE)?,
            ret.into(),
        ),
        (track, _, None) => (
            Render::with_audio(project, pool, track, from, to, tail, SAMPLE_RATE)?,
            track.unwrap_or("mix").into(),
        ),
    };
    Ok((render.prepare_plugins()?, scope))
}

fn render_wav(
    project: &Project,
    path: Option<&Path>,
    file: &str,
    options: Options,
) -> Result<WavReport> {
    let output = Path::new(file);
    render_target(path, output)?;
    let pool = render_pool(project, path, options.rate)?;
    query_wav::render(project, &pool, output, options)
        .with_context(|| format!("could not render {file}"))
}

fn render_target(path: Option<&Path>, output: &Path) -> Result<()> {
    if output
        .canonicalize()
        .is_ok_and(|dest| path.and_then(|source| source.canonicalize().ok()) == Some(dest))
    {
        bail!("the WAV path must not be the project file.");
    }
    Ok(())
}

fn render_pool(project: &Project, path: Option<&Path>, rate: u32) -> Result<AudioPool> {
    Ok(media::render_pool(
        project,
        path.and_then(Path::parent),
        rate,
        None,
    )?)
}

pub(crate) fn clip_list(
    project: &Project,
    track: Option<&str>,
    missing: impl Fn(&str) -> bool,
) -> Result<Value> {
    if let Some(id) = track {
        project.track(id)?;
    }
    let clips = project
        .tracks()
        .iter()
        .filter(|item| track.is_none_or(|id| id == item.id()))
        .flat_map(|track| {
            let missing = &missing;
            track.clips().iter().enumerate().map(move |(index, clip)| {
                let mut row = json!({
                    "id": clip.id(), "track": track.id(), "start": clip.start().beats(),
                    "length": clip.length().beats(), "span": clip.span().beats(), "loops": clip.loops(),
                    "end": clip.end().beats(), "notes": clip.notes().len(), "muted": clip.muted(),
                });
                if let Some(audio) = clip.audio() {
                    row["file"] = json!(audio.file());
                    row["offset"] = json!(audio.offset());
                    row["gain_db"] = json!(audio.gain_db());
                    if audio.pitch_cents() != 0 {
                        row["pitch_cents"] = json!(audio.pitch_cents());
                    }
                    if let Some(bpm) = audio.source_tempo() {
                        row["source_tempo"] = json!(bpm);
                    }
                    if let Some(swing) = audio.swing() {
                        row["swing"] = json!(swing);
                    }
                    row["missing"] = json!(missing(audio.file()));
                    row["fade_in"] = json!(audio.fade_in());
                    row["fade_out"] = json!(audio.fade_out());
                    row["curve"] = json!(audio.curve());
                    row["crossfade"] = json!(audio.crossfade());
                    row["crossfade_active"] = json!(track.crossfade_beats(index) > 0.0);
                }
                row
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"clips": clips}))
}

/// Command syntax, parameters and examples for text clients.
pub fn command_catalog() -> Value {
    let mut specs = registry().iter().collect::<Vec<_>>();
    specs.sort_by_key(|spec| spec.parts().0);
    let commands = specs
        .into_iter()
        .map(|spec| {
            json!({
                "name": spec.name, "group": spec.parts().0, "kind": spec.kind,
                "undoable": spec.kind == Kind::Edit, "summary": spec.summary,
                "params": spec.params.iter().map(parameter).collect::<Vec<_>>(),
                "example": spec.example, "needs_app": spec.needs_app(),
            })
        })
        .collect::<Vec<_>>();
    json!({"commands": commands})
}

fn parameter(param: &ParamSpec) -> Value {
    let ty = json!(param.ty);
    json!({
        "name": param.name, "type": ty["type"], "required": param.required, "default": param.default,
        "min": ty["min"], "max": ty["max"], "help": param.help,
        "unit": if matches!(param.ty, ParamType::Beats | ParamType::SongBeat) { json!("beats") } else { ty["unit"].clone() },
        "values": if matches!(param.ty, ParamType::OnOff) { json!(["on", "off"]) } else { ty["values"].clone() },
    })
}

/// Creates a blank project on disk without replacing an existing file.
///
/// # Errors
/// Returns an error for an invalid filename or if the project cannot be saved.
pub fn create_project(file: &Path) -> Result<()> {
    let stem = file
        .file_stem()
        .context("pass a project filename.")?
        .to_string_lossy();
    match Project::with_starter_tracks(stem).save_new(file) {
        Err(FileError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            bail!("project already exists: {}.", file.display());
        }
        result => result.with_context(|| format!("could not create {}", file.display())),
    }
}

fn patch_show(project: &Project, patch: &str) -> Result<Value> {
    if !patch.starts_with(LIBRARY_PREFIX) {
        return Ok(json!(project.patch(patch)?));
    }
    let library = Library::read();
    let sound = library.sound(patch)?;
    let mut row = json!(sound.project.patch(sound.entry().id.name)?);
    row["origin"] = json!(CatalogOrigin::Library);
    row["reference"] = json!(patch);
    Ok(with_warnings(row, &library))
}

fn sound_export(project: &Project, command: &Command) -> Option<Result<Value>> {
    Some(match command {
        Command::KitExport {
            kit,
            file,
            r#as,
            replace,
        } => export_kit(project, kit, file.as_deref(), r#as.as_deref(), *replace),
        Command::PatchExport {
            patch,
            file,
            r#as,
            replace,
        } => export_patch(project, patch, file.as_deref(), r#as.as_deref(), *replace),
        _ => return None,
    })
}

fn check_file_export(alias: Option<&str>, replace: bool) -> Result<()> {
    if alias.is_some() {
        bail!("--as is only available when saving to the sound library; omit the file.");
    }
    if replace {
        bail!("--replace is only available when saving to the sound library; omit the file.");
    }
    Ok(())
}

fn export_kit(
    project: &Project,
    kit: &str,
    file: Option<&str>,
    alias: Option<&str>,
    replace: bool,
) -> Result<Value> {
    if let Some(file) = file {
        check_file_export(alias, replace)?;
        project.export_kit(kit, Path::new(file))?;
        return Ok(json!({"file": file}));
    }
    let (graph, _) = project.resolve_kit(kit)?;
    let name = alias.unwrap_or_else(|| graph.name());
    let (path, replace) = sound_library::export_target(name, replace)?;
    project
        .export_kit_as(kit, &path, alias, replace)
        .map_err(|error| {
            if error.code() == "kit_file_exists" {
                sound_library::file_conflict(name)
            } else {
                error
            }
        })?;
    Ok(json!({"file": path.to_string_lossy()}))
}

fn export_patch(
    project: &Project,
    patch: &str,
    file: Option<&str>,
    alias: Option<&str>,
    replace: bool,
) -> Result<Value> {
    let patch = project.patch(patch)?;
    if let Some(file) = file {
        check_file_export(alias, replace)?;
        patch
            .export(Path::new(file))
            .with_context(|| format!("could not export patch to {file}"))?;
        return Ok(json!({"file": file}));
    }
    sound_library::check_portable_samples(patch)?;
    let copy = alias.map(|name| patch.renamed(name)).transpose()?;
    let patch = copy.as_ref().unwrap_or(patch);
    let (path, replace) = sound_library::export_target(patch.name(), replace)?;
    patch.export_file(&path, replace).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            return sound_library::file_conflict(patch.name());
        }
        CommandError::new(
            "library_export",
            format!("could not save {}: {error}", path.display()),
            "Check that the sound library is writable, or pass a new filename in a writable folder.",
        )
    })?;
    Ok(json!({"file": path.to_string_lossy()}))
}

fn with_warnings(mut result: Value, library: &Library) -> Value {
    if !library.warnings().is_empty() {
        result["warnings"] = json!(library.warnings());
    }
    result
}

fn sound_tracks(project: &Project) -> BTreeMap<CatalogId<'_>, Vec<&str>> {
    let mut tracks = BTreeMap::<_, Vec<_>>::new();
    for track in project.tracks() {
        if track.kind() == TrackKind::Notes
            && let Some(entry) = project.track_sound(track)
        {
            tracks.entry(entry.id).or_default().push(track.id());
        }
    }
    tracks
}

fn patch_list(project: &Project, filter: CatalogFilter<'_>) -> Result<Value, CommandError> {
    let tracks = sound_tracks(project);
    let mut users = BTreeMap::<_, Vec<_>>::new();
    for entry in project.catalog() {
        if let CatalogPayload::Kit(kit) = entry.payload {
            let reference = project.sound_reference(entry.id);
            for pad in kit.pads() {
                let (_, target) = project.resolve_pad(entry.id.origin, pad)?;
                users
                    .entry(target)
                    .or_default()
                    .push((reference.clone(), pad.note));
            }
        }
    }
    let library = if filter.origin == Some(CatalogOrigin::Library) {
        Library::read()
    } else {
        Library::default()
    };
    let patches: Vec<_> = filter
        .apply(project.catalog().chain(library.entries()))
        .map(|entry| {
            let mut pads = users.remove(&entry.id).unwrap_or_default();
            pads.sort_unstable();
            let kits: Vec<_> = pads
                .into_iter()
                .map(|(kit, note)| json!({"kit": kit, "note": note}))
                .collect();
            json!({
                "name": entry.id.name,
                "factory": entry.id.origin == CatalogOrigin::Factory,
                "reference": project.sound_reference(entry.id),
                "tracks": tracks.get(&entry.id).map_or(&[][..], Vec::as_slice),
                "kits": kits,
                "id": entry.id.reference(),
                "origin": entry.id.origin,
                "kind": entry.kind(),
                "category": entry.category,
                "tags": entry.tags,
                "preview": entry.preview,
            })
        })
        .collect();
    Ok(with_warnings(json!({"patches": patches}), &library))
}

fn kit_list(project: &Project) -> Result<Value, CommandError> {
    let tracks = sound_tracks(project);
    let library = Library::read();
    let mut kits = Vec::new();
    for entry in project.catalog().chain(library.entries()) {
        if let CatalogPayload::Kit(kit) = entry.payload {
            kits.push(kit_row(project, kit, entry.id, &tracks)?);
        }
    }
    Ok(with_warnings(json!({"kits": kits}), &library))
}

fn kit_show(project: &Project, kit: &str) -> Result<Value, CommandError> {
    if kit.starts_with(LIBRARY_PREFIX) {
        let library = Library::read();
        let sound = library.sound(kit)?;
        let id = sound.entry().id;
        let (kit, _) = sound.project.resolve_kit(id.name)?;
        return Ok(with_warnings(
            kit_row(project, kit, id, &BTreeMap::new())?,
            &library,
        ));
    }
    let (kit, id) = project.resolve_kit(kit)?;
    kit_row(project, kit, id, &sound_tracks(project))
}

fn kit_row(
    project: &Project,
    kit: &Kit,
    id: CatalogId<'_>,
    tracks: &BTreeMap<CatalogId<'_>, Vec<&str>>,
) -> Result<Value, CommandError> {
    let mut pads = Vec::new();
    for pad in kit.pads() {
        let reference = if id.origin == CatalogOrigin::Library {
            // The bundle's validated references select a factory or bundled patch.
            pad.patch.as_str().into()
        } else {
            let (_, target) = project.resolve_pad(id.origin, pad)?;
            project.sound_reference(target)
        };
        pads.push(json!({
            "note": pad.note, "label": pad.label,
            "patch": reference, "pitch": pad.pitch,
        }));
    }
    Ok(json!({
        "name": id.name, "origin": id.origin.as_str(), "reference": project.sound_reference(id),
        "tracks": tracks.get(&id).map_or(&[][..], Vec::as_slice), "pads": pads,
    }))
}
