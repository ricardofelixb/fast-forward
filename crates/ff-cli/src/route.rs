use std::{
    io::{self, BufRead},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use ff_core::{Command, Document, FileError, Kind, Project};
use ff_engine::{Request, Session, Status, audio::AudioOptions, ipc, query};
use serde_json::{Value, json};

use crate::output;

const NOT_RUNNING: &str =
    "Fast Forward is not running. Start it with ff serve, or pass -p FILE to edit a project file.";

pub(crate) fn run(mut command: Command, project: Option<&Path>, json: bool) -> Result<()> {
    if command == Command::Commands {
        return output::commands(json);
    }
    if command == Command::Blocks {
        return output::patches::blocks(json);
    }
    if let Command::ProjectNew { file } = command {
        return create(Path::new(&file), json);
    }
    if let Command::Serve {
        file,
        buffer,
        no_audio,
        no_midi,
    } = command
    {
        let socket = ipc::socket_path()?;
        let server = ipc::Server::bind(&socket)?;
        let session = Session::start_with_options(
            file.map(PathBuf::from),
            AudioOptions { buffer, no_audio },
            no_midi,
        )?;
        output::listening(&socket)?;
        return server.run(&session);
    }
    let spec = command.spec();
    let original = absolute_file(&mut command)?;
    let mut result = if let Some(file) = project {
        if spec.needs_app() {
            bail!(
                "{} only works in a running app. Drop -p to use it live.",
                spec.name
            );
        }
        headless(file, command)?
    } else {
        let stream = ipc::connect()?.context(NOT_RUNNING)?;
        ipc::send(stream, &request(command)?)?.result?
    };
    if matches!(spec.name, "render" | "patch export")
        && let Some(file) = original
    {
        result["file"] = Value::String(file);
    }
    output::result(spec.name, result, json)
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

fn headless(file: &Path, command: Command) -> Result<Value> {
    let edit = command.spec().kind == Kind::Edit;
    if edit {
        check_conflict(file)?;
    }
    if let Command::Render { file, .. } = &command {
        check_conflict(Path::new(file))?;
    }
    let project =
        Project::load(file).with_context(|| format!("could not load {}", file.display()))?;
    if !edit {
        return query::execute(&project, Some(file), 0, &command);
    }
    let mut document = Document::new(project);
    let result = match request(command)? {
        Request::Command(edit) => document.execute(edit)?,
        Request::Batch(commands) => document.execute_numbered_batch(commands)?,
    };
    if document.revision() > 0 {
        document
            .project()
            .save(file)
            .with_context(|| format!("could not save {}", file.display()))?;
    }
    Ok(json!(result))
}

fn absolute_file(command: &mut Command) -> Result<Option<String>> {
    let file = if let Command::Save { file } | Command::Open { file, .. } = command {
        file.as_mut()
    } else if let Command::Render { file, .. }
    | Command::PatchImport { file, .. }
    | Command::PatchExport { file, .. } = command
    {
        Some(file)
    } else {
        None
    };
    let Some(file) = file else {
        return Ok(None);
    };
    let absolute = std::path::absolute(file.as_str())?;
    let absolute = absolute
        .to_str()
        .context("the absolute filename must be UTF-8")?;
    Ok(Some(std::mem::replace(file, absolute.to_owned())))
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

fn create(file: &Path, json: bool) -> Result<()> {
    let stem = file
        .file_stem()
        .context("pass a project filename.")?
        .to_string_lossy();
    match Project::new(stem).save_new(file) {
        Err(FileError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            bail!("project already exists: {}.", file.display());
        }
        result => result.with_context(|| format!("could not create {}", file.display()))?,
    }
    output::created(file, json)
}
