use std::{
    io::{self, BufRead},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use ff_core::{Command, Document, Kind, Project};
use ff_engine::{
    Controller, ControllerOptions, Request, RequestError, Status, audio::AudioOptions,
    execute_batch, execute_edit, ipc, query,
};
#[cfg(feature = "ui")]
use ff_engine::{Session, SessionHandle, UiLink};
use serde_json::{Value, json};

use crate::output;

pub(crate) mod ableton;
mod generate;
pub(crate) mod listen;
mod serve;
mod shutdown_signals;
#[cfg(test)]
mod tests;

const NOT_RUNNING: &str = "Fast Forward is not running. Start it with fast-forward serve, or pass -p FILE to edit a project file.";

enum Confirmation {
    Pan(String, f64),
    Solo(String),
    MasterVolume(f64),
    MasterLimiter(Option<f64>),
    PluginList(Option<String>),
}

impl Confirmation {
    fn for_command(command: &Command, json: bool) -> Option<Self> {
        if json {
            None
        } else if let Command::TrackPan { track, pan } = command {
            Some(Self::Pan(track.clone(), *pan))
        } else if let Command::TrackSolo { track, .. } = command {
            Some(Self::Solo(track.clone()))
        } else if let Command::MasterVolume { db } = command {
            Some(Self::MasterVolume(*db))
        } else if let Command::MasterLimiter { gain_db, .. } = command {
            Some(Self::MasterLimiter(*gain_db))
        } else if let Command::PluginList { kind } = command {
            Some(Self::PluginList(kind.clone()))
        } else {
            None
        }
    }
}

pub(crate) fn run(command: Command, project: Option<&Path>, json: bool) -> Result<()> {
    if command == Command::Commands {
        return output::commands(json);
    }
    if matches!(
        command,
        Command::Generate { .. } | Command::GenerateModels | Command::GenerateModelsDir { .. }
    ) {
        return generate::route(command, project, json);
    }
    if matches!(command, Command::ImportAbleton { .. }) {
        return ableton::run(command, project, json);
    }
    if command == Command::Blocks {
        return output::patches::blocks(json);
    }
    if let Command::Skill { reference } = command {
        return output::skill(reference.as_deref(), json);
    }
    if command == Command::SkillInstall {
        return crate::skill::install::run(json);
    }
    if matches!(command, Command::LauncherInstall | Command::LauncherRemove) {
        return run_launcher(command == Command::LauncherInstall, json);
    }
    if let Command::ControllerSetup { print } = command {
        return crate::controller::setup(print, json);
    }
    if command == Command::ControllerStatus {
        return crate::controller::status(json);
    }
    if let Command::ProjectNew { file } = command {
        let file = Path::new(&file);
        query::create_project(file)?;
        return output::created(file, json);
    }
    if let Command::Serve {
        file,
        buffer,
        no_audio,
        no_midi,
    } = command
    {
        return serve::run(
            file.map(PathBuf::from),
            AudioOptions::from_preference(buffer, no_audio),
            no_midi,
            |session| (!no_midi).then(|| Controller::start(session, ControllerOptions::default())),
        );
    }
    run_routed(command, project, json)
}

fn run_routed(mut command: Command, project: Option<&Path>, json: bool) -> Result<()> {
    let history = command.listen_history().is_some();
    if history {
        command.validate()?;
        if project.is_some() {
            return Err(query::listen_live_only().into());
        }
    }
    let mut lease = if let Command::Listen { out, .. } = &mut command
        && out.is_none()
    {
        let mut path = String::new();
        let lease = listen::Lease::claim(&mut path)?;
        *out = Some(path);
        Some(lease)
    } else {
        None
    };
    let spec = command.spec();
    let original = absolute_file(&mut command)?;
    if project.is_none() && matches!(command, Command::Open { .. }) {
        return open(command, json);
    }
    let confirmation = Confirmation::for_command(&command, json);
    let send = if !json && let Command::SendSet { track, ret, db } = &command {
        Some((track.clone(), ret.clone(), *db))
    } else {
        None
    };
    let (mut result, toggle) = if let Some(file) = project {
        headless(file, command, confirmation.as_ref())?
    } else if let Some(stream) = ipc::connect()? {
        let reply = ipc::send(stream, &request(command)?)?;
        (reply.result?, reply.soloed.or(reply.limiter))
    } else if history {
        return Err(query::listen_live_only().into());
    } else if let Some(reply) = query::standalone(&command) {
        (reply?, None)
    } else if let Some(error) =
        routed_live_only(spec.name, "Start a session with fast-forward serve.")
    {
        return Err(error.into());
    } else {
        bail!(NOT_RUNNING);
    };
    if let Some(confirmation) = confirmation {
        return match confirmation {
            Confirmation::Pan(track, pan) => output::panned(&track, pan),
            Confirmation::Solo(track) => {
                output::soloed(&track, toggle.context("missing committed solo state")?)
            }
            Confirmation::MasterVolume(db) => output::master_volume(db),
            Confirmation::MasterLimiter(gain_db) => {
                output::master_limiter(toggle.context("missing committed limiter state")?, gain_db)
            }
            Confirmation::PluginList(kind) => output::plugins(&result, kind.as_deref()),
        };
    }
    if let Some((track, ret, db)) = send {
        return output::sent(&track, &ret, db);
    }
    if (matches!(spec.name, "render" | "patch export" | "kit export")
        || (!json && spec.name == "save"))
        && let Some(file) = original
    {
        result["file"] = Value::String(file);
    }
    let print = || output::result(spec.name, result, json);
    if let Some(lease) = &mut lease {
        lease.publish(print)
    } else {
        print()
    }
}

#[cfg(feature = "ui")]
fn run_launcher(install: bool, json: bool) -> Result<()> {
    if install {
        crate::launcher::install(json)
    } else {
        crate::launcher::remove(json)
    }
}

#[cfg(not(feature = "ui"))]
fn run_launcher(_install: bool, _json: bool) -> Result<()> {
    bail!("this build has no window, so there is nothing to launch.");
}

fn routed_live_only(command: &str, hint: &str) -> Option<RequestError> {
    let code = if command.starts_with("input ") {
        "input_live_only"
    } else if command.starts_with("hum ") {
        "hum_live_only"
    } else if command.starts_with("cue ") {
        "cue_live_only"
    } else if command.starts_with("ab ") {
        "ab_live_only"
    } else if command == "audio buffer" {
        "audio_live_only"
    } else if command == "plugin show" {
        "plugin_live_only"
    } else {
        return None;
    };
    Some(RequestError {
        code: code.into(),
        message: format!("{command} only works in a running app. {hint}"),
        hint: hint.into(),
        details: None,
    })
}

fn open(command: Command, json: bool) -> Result<()> {
    let Command::Open {
        file,
        buffer,
        no_audio,
        no_midi,
        ..
    } = &command
    else {
        unreachable!("open is routed only for Command::Open");
    };
    if let Some(stream) = ipc::connect()? {
        if file.is_some() {
            return output::result("open", ipc::send(stream, &command.into())?.result?, json);
        }
        let status: Status =
            serde_json::from_value(ipc::send(stream, &Command::Status.into())?.result?)?;
        return output::already_running(status.pid, json);
    }
    start_window(
        file.as_deref(),
        AudioOptions::from_preference(*buffer, *no_audio),
        *no_midi,
    )
}

#[cfg(feature = "ui")]
fn start_window(file: Option<&str>, audio: AudioOptions, no_midi: bool) -> Result<()> {
    run_window(
        file,
        audio,
        no_midi,
        |session| (!no_midi).then(|| Controller::start(session, ControllerOptions::default())),
        |session, controller| {
            ff_ui::run(
                session,
                ff_ui::UiOptions {
                    parse_line: crate::cli::parse_line,
                    controller,
                },
            )
        },
    )
}

#[cfg(feature = "ui")]
fn run_window(
    file: Option<&str>,
    audio: AudioOptions,
    no_midi: bool,
    start_controller: impl FnOnce(SessionHandle) -> Option<Controller>,
    show_window: impl FnOnce(SessionHandle, Option<UiLink>) -> Result<()>,
) -> Result<()> {
    let server = ipc::Server::bind(&ipc::socket_path()?)?;
    let mut signals = shutdown_signals::ShutdownSignals::register()?;
    let session = Session::open_with_options(file.map(PathBuf::from), audio, no_midi)?;
    let controller = start_controller(session.clone());
    let ui_link = controller.as_ref().map(Controller::link);
    let handle = session.clone();
    let quit = session.clone();
    signals.watch(
        move || quit.request_shutdown(),
        || {
            let shutdown = server.shutdown_handle();
            let ipc = std::thread::Builder::new()
                .name("ff-ipc".into())
                .spawn(move || server.run(&handle))?;
            let window = show_window(session, ui_link);
            shutdown.stop();
            let result = ipc
                .join()
                .map_err(|_panic| anyhow::anyhow!("the IPC server stopped unexpectedly"))?;
            window.and(result)
        },
    )
}

#[cfg(not(feature = "ui"))]
fn start_window(_file: Option<&str>, _audio: AudioOptions, _no_midi: bool) -> Result<()> {
    bail!("this build has no window. Use fast-forward serve.")
}

fn check_conflict(file: &Path) -> Result<()> {
    if let Some(stream) = ipc::connect()? {
        let status: Status =
            serde_json::from_value(ipc::send(stream, &Command::Status.into())?.result?)?;
        if let Some(open) = status.project_path
            && (std::path::absolute(file)? == open
                || file
                    .canonicalize()
                    .is_ok_and(|path| open.canonicalize().ok() == Some(path)))
        {
            bail!(
                "{} is open in the running app. Drop -p to edit it live.",
                file.display()
            );
        }
    }
    Ok(())
}

fn headless(
    file: &Path,
    command: Command,
    confirmation: Option<&Confirmation>,
) -> Result<(Value, Option<bool>)> {
    let spec = command.spec();
    if spec.needs_app() {
        if let Some(error) = routed_live_only(spec.name, "Drop -p to use it live.") {
            return Err(error.into());
        }
        bail!(
            "{} only works in a running app. Drop -p to use it live.",
            spec.name
        );
    }
    let edit = spec.kind == Kind::Edit;
    if edit {
        check_conflict(file)?;
    }
    if let Command::Render { file, .. } = &command {
        check_conflict(Path::new(file))?;
    }
    let project =
        Project::load(file).with_context(|| format!("could not load {}", file.display()))?;
    if !edit {
        return Ok((query::execute(&project, Some(file), 0, &command)?, None));
    }
    let mut document = Document::new(project);
    let result = match request(command)? {
        Request::Command(edit) => execute_edit(&mut document, edit, file.parent())?,
        Request::Batch(commands) => execute_batch(&mut document, commands, file.parent())?,
    };
    if document.revision() > 0 {
        document
            .project()
            .save(file)
            .with_context(|| format!("could not save {}", file.display()))?;
    }
    let toggle = match confirmation {
        Some(Confirmation::Solo(track)) => Some(document.project().track(track)?.soloed()),
        Some(Confirmation::MasterLimiter(_)) => Some(document.project().master().limiter),
        _ => None,
    };
    Ok((json!(result), toggle))
}

pub(crate) fn absolute_file(command: &mut Command) -> Result<Option<String>> {
    let file = if let Command::Save { file }
    | Command::Open { file, .. }
    | Command::PatchExport { file, .. }
    | Command::KitExport { file, .. }
    | Command::Listen { out: file, .. } = command
    {
        file.as_mut()
    } else if let Command::SampleSet { file, .. } = command {
        (!file.starts_with("factory:")).then_some(file)
    } else if let Command::Render { file, .. }
    | Command::AudioInfo { file }
    | Command::AudioMeasure { file, .. }
    | Command::AudioTempo { file, .. }
    | Command::AudioScale { file }
    | Command::AudioFundamental { file }
    | Command::AudioImport { file, .. }
    | Command::PatchImport { file, .. }
    | Command::KitImport { file, .. }
    | Command::PluginPresetFolderSet { folder: file, .. } = command
    {
        Some(file)
    } else if let Command::AudioCompare { a, b, .. } = command {
        make_absolute(a)?;
        make_absolute(b)?;
        None
    } else {
        None
    };
    file.map(make_absolute).transpose()
}

fn make_absolute(file: &mut String) -> Result<String> {
    let absolute = std::path::absolute(file.as_str())?;
    let absolute = absolute
        .to_str()
        .context("the absolute filename must be UTF-8")?;
    Ok(std::mem::replace(file, absolute.to_owned()))
}

fn request(command: Command) -> Result<Request> {
    if matches!(command, Command::Batch) {
        return Ok(Request::Batch(read_batch(io::stdin().lock())?));
    }
    Ok(command.into())
}

fn read_batch(input: impl BufRead) -> Result<Vec<(usize, Command)>> {
    let mut cmds = Vec::new();
    for (index, line) in input.lines().enumerate() {
        let number = index + 1;
        let line = line.with_context(|| format!("could not read line {number}"))?;
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let value: Value =
            serde_json::from_str(text).with_context(|| format!("line {number}: invalid JSON"))?;
        let name = value["cmd"].as_str().unwrap_or("batch").to_owned();
        let mut cmd = Command::parse_wire(value).map_err(|error| error.at_line(number, &name))?;
        absolute_file(&mut cmd).with_context(|| format!("line {number} ({name})"))?;
        cmds.push((number, cmd));
    }
    Ok(cmds)
}
