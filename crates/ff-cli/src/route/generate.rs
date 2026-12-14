use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use ff_core::{Command, Project, Ticks, write_atomic};
use ff_engine::{Status, ipc};
use ff_generate::{Audio, Backend, Request};
use hound::{SampleFormat, WavSpec, WavWriter};
use serde_json::{Value, json};

use super::{absolute_file, check_conflict, headless};
use crate::output;

#[cfg(test)]
mod tests;

pub(super) fn route(command: Command, project: Option<&Path>, json: bool) -> Result<()> {
    if command == Command::GenerateModels {
        return output::generation_models(json);
    }
    if let Command::GenerateModelsDir { path, reset } = command {
        let dir = if let Some(path) = path {
            let path =
                std::path::absolute(path).context("could not resolve the models directory")?;
            ff_generate::set_models_dir(&path)?
        } else {
            if reset {
                ff_generate::reset_models_dir()?;
            }
            ff_generate::models_dir()?
        };
        return output::generation_models_dir(&dir, json);
    }
    let result = run(command, project, |model, request| {
        ff_generate::generate(model, request, output::generation_progress())
    })?;
    output::result("generate", result, json)
}

fn run(
    command: Command,
    project: Option<&Path>,
    infer: impl FnOnce(&str, &Request<'_>) -> Result<Audio>,
) -> Result<Value> {
    let Command::Generate {
        model,
        prompt,
        seed,
        negative_prompt,
        cfg,
        bars,
        seconds,
        track,
        start,
        out,
    } = command
    else {
        unreachable!("generation is routed only for Command::Generate");
    };
    let request = |seconds| Request {
        prompt: &prompt,
        seconds,
        seed,
        negative_prompt: negative_prompt.as_deref(),
        cfg,
    };
    let (mut result, audio) = if let Some((song, live)) = song(project)? {
        let (Some(bars), Some(track), Some(start), None, None) = (bars, track, start, seconds, out)
        else {
            bail!("with a song, pass --bars, --track and --start instead of --seconds and --out");
        };
        let length = Ticks::try_from(f64::from(bars) * Ticks::BAR.beats())?;
        song.check_audio_import_slot(&track, start, length)?;
        let path = project
            .or_else(|| live.as_ref()?.project_path.as_deref())
            .context("missing song path")?;
        let temp = staging(path)?;
        let file = temp.path().join("generated.wav");
        let audio = infer(&model, &request(length.beats() * 60.0 / song.tempo()))?;
        wav(&file, &audio)?;
        let mut import = Command::AudioImport {
            file: file
                .to_str()
                .context("the temporary filename must be UTF-8")?
                .to_owned(),
            track: Some(track),
            start: Some(start),
            length: Some(length),
            seconds: None,
            source_stem: None,
        };
        absolute_file(&mut import)?;
        (
            import_clip(path, live.as_ref(), song.tempo(), import)?,
            audio,
        )
    } else {
        let (Some(seconds), Some(out), None, None, None) = (seconds, out, bars, track, start)
        else {
            bail!(
                "without a song, pass --seconds and --out instead of --bars, --track and --start"
            );
        };
        let path = Path::new(&out);
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wav")),
            "--out must name a WAV file"
        );
        // A bare filename uses the current directory, as in write_atomic.
        if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            ensure!(
                parent.is_dir(),
                "--out requires an existing directory: {}",
                parent.display()
            );
        }
        ensure!(!path.try_exists()?, "{} already exists", path.display());
        let audio = infer(&model, &request(seconds))?;
        wav(path, &audio)?;
        (
            json!({"file": out, "seconds": audio.frames.len() as f64 / f64::from(audio.sample_rate)}),
            audio,
        )
    };
    result["model"] = json!(model);
    result["seed"] = json!(seed);
    result["backend"] = json!(match audio.backend {
        Backend::Cuda => "cuda",
        Backend::Cpu => "cpu",
    });
    Ok(result)
}

fn song(path: Option<&Path>) -> Result<Option<(Project, Option<Status>)>> {
    if let Some(path) = path {
        check_conflict(path)?;
        let song =
            Project::load(path).with_context(|| format!("could not load {}", path.display()))?;
        return Ok(Some((song, None)));
    }
    let Some(stream) = ipc::connect()? else {
        return Ok(None);
    };
    let status: Status =
        serde_json::from_value(ipc::send(stream, &Command::Status.into())?.result?)?;
    ensure!(
        status.project_path.is_some(),
        "save the current song before generating a clip: fast-forward save song.ffp"
    );
    let state = live_request(Command::State)?;
    ensure!(
        state["revision"].as_u64() == Some(status.revision),
        "the song changed; retry generation"
    );
    Ok(Some((serde_json::from_value(state)?, Some(status))))
}

fn staging(path: &Path) -> Result<tempfile::TempDir> {
    let folder = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let temp = tempfile::tempdir()?;
    // Import references files already in the song folder in place. The WAV must outlive staging.
    if temp.path().canonicalize()?.starts_with(&folder) {
        let parent = folder
            .parent()
            .context("cannot stage generated audio outside the song folder")?;
        return tempfile::tempdir_in(parent)
            .context("set TMPDIR to a writable directory outside the song folder");
    }
    Ok(temp)
}

fn import_clip(path: &Path, live: Option<&Status>, tempo: f64, command: Command) -> Result<Value> {
    if let Some(before) = live {
        let now: Status = serde_json::from_value(live_request(Command::Status)?)?;
        ensure!(
            now.pid == before.pid
                && now.project_path == before.project_path
                && now.revision == before.revision,
            "the song changed during generation; retry generation"
        );
        return live_request(command);
    }
    ensure!(
        Project::load(path)?.tempo().to_bits() == tempo.to_bits(),
        "the song tempo changed during generation; retry generation"
    );
    Ok(headless(path, command, None)?.0)
}

fn live_request(command: Command) -> Result<Value> {
    let stream = ipc::connect()?.context("the live session closed during generation")?;
    Ok(ipc::send(stream, &command.into())?.result?)
}

fn wav(path: &Path, audio: &Audio) -> Result<()> {
    write_atomic(path, false, |file| -> Result<()> {
        let spec = WavSpec {
            channels: 2,
            sample_rate: audio.sample_rate,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let mut writer = WavWriter::new(std::io::BufWriter::new(file), spec)?;
        for sample in audio.frames.iter().flatten() {
            writer.write_sample(*sample)?;
        }
        writer.finalize()?;
        Ok(())
    })
    .with_context(|| format!("could not write {}", path.display()))
}
