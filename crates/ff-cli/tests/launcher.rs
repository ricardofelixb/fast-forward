//! Launcher commands never touch the real user's data or need a running app.
#![forbid(unsafe_code)]

#[cfg(feature = "ui")]
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use std::{
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;
#[cfg(feature = "ui")]
use serde_json::json;
use tempfile::tempdir;

#[cfg(feature = "ui")]
const DESKTOP: &str = "applications/fast-forward.desktop";
#[cfg(feature = "ui")]
const ICON: &str = "icons/hicolor/scalable/apps/fast-forward.svg";
#[cfg(feature = "ui")]
const MIME: &str = "mime/packages/fast-forward.xml";

const BINARIES: [&str; 2] = [env!("CARGO_BIN_EXE_fast-forward"), env!("CARGO_BIN_EXE_ff")];

fn ff(root: &Path, args: &[&str]) -> Command {
    launcher_client(BINARIES[0], root, args)
}

fn launcher_client(binary: &str, root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("PATH", "")
        .args(args);
    command
}

fn run(command: &mut Command) -> String {
    let output = command.output().expect("run ff");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("CLI output is UTF-8")
}

fn fail(command: &mut Command) -> Output {
    let output = command.output().expect("run ff");
    assert_eq!(output.status.code(), Some(1), "{command:?}: {output:?}");
    assert_eq!(output.stdout, b"");
    output
}

#[cfg(feature = "ui")]
fn validate(entry: &Path) {
    let output = Command::new("desktop-file-validate")
        .arg(entry)
        .output()
        .expect("install desktop-file-utils to run the launcher tests");
    assert!(output.status.success(), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
}

#[cfg(feature = "ui")]
fn binary_in(root: &Path, directory: &str, binary: &str) -> PathBuf {
    let dir = root.join(directory);
    fs::create_dir(&dir).expect("create binary directory");
    let name = Path::new(binary)
        .file_name()
        .expect("Cargo binary has a name");
    let path = dir.join(name);
    fs::copy(binary, &path).expect("copy binary");
    path.canonicalize().expect("canonical copied binary path")
}

#[cfg(feature = "ui")]
#[test]
fn install_writes_a_valid_desktop_entry_and_the_embedded_icon() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let entry = dir.join("data").join(DESKTOP);
    let icon = dir.join("data").join(ICON);
    let exe = Path::new(BINARIES[0]).canonicalize().unwrap();
    let output = run(&mut ff(dir, &["launcher", "install"]));
    assert!(output.contains(entry.to_str().unwrap()));
    assert!(output.contains(icon.to_str().unwrap()));
    assert!(output.contains(dir.join("data").join(MIME).to_str().unwrap()));
    for tool in ["update-mime-database", "update-desktop-database"] {
        assert!(output.contains(&format!("Skipped cache refresh: {tool} not found.")));
    }
    assert!(output.ends_with("Fast Forward is in the app launcher.\n"));
    assert_eq!(
        fs::read_to_string(&entry).unwrap(),
        format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Fast Forward\n\
             Comment=The AI+Human DAW\n\
             Exec={exe} open %f\n\
             TryExec={exe}\n\
             Icon=fast-forward\n\
             MimeType=application/x-fast-forward-project;\n\
             Terminal=false\n\
             Categories=AudioVideo;Audio;Midi;Sequencer;\n\
             StartupWMClass=fast-forward\n",
            exe = exe.display(),
        )
    );
    assert_eq!(
        fs::read(icon).unwrap(),
        include_bytes!("../assets/fast-forward.svg")
    );
    validate(&entry);
}

#[cfg(feature = "ui")]
#[test]
fn reinstall_replaces_the_files_and_quotes_the_moved_executable() {
    for binary in BINARIES {
        let tmp = tempdir().unwrap();
        let dir = tmp.path();
        let entry = dir.join("data").join(DESKTOP);
        let icon = dir.join("data").join(ICON);
        let mime = dir.join("data").join(MIME);
        run(&mut launcher_client(binary, dir, &["launcher", "install"]));
        let package = fs::read_to_string(&mime).unwrap();
        fs::write(&icon, "old icon").unwrap();
        fs::write(&mime, "old MIME package").unwrap();

        let exe = binary_in(dir, "moved $release", binary);
        let mut command = Command::new(&exe);
        command
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("PATH", "")
            .args(["launcher", "install", "--json"]);
        let output: Value = serde_json::from_str(&run(&mut command)).unwrap();
        assert_eq!(
            output,
            json!({"desktop": entry, "icon": icon, "mime": mime, "exec": exe,
                "missing_tools": ["update-mime-database", "update-desktop-database"]})
        );
        let desktop = fs::read_to_string(&entry).unwrap();
        assert!(desktop.lines().any(|line| line
            == format!(
                "Exec=\"{}/moved \\\\$release/{}\" open %f",
                exe.parent().unwrap().parent().unwrap().display(),
                exe.file_name().unwrap().display(),
            )));
        assert!(
            desktop
                .lines()
                .any(|line| line == format!("TryExec={}", exe.display()))
        );
        validate(&entry);
        assert_eq!(
            fs::read(&icon).unwrap(),
            include_bytes!("../assets/fast-forward.svg")
        );
        assert_eq!(fs::read_to_string(&mime).unwrap(), package);
        for file in [&entry, &icon, &mime] {
            let files: Vec<_> = fs::read_dir(file.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            assert_eq!(files, std::slice::from_ref(file));
        }
    }
}

#[cfg(feature = "ui")]
#[test]
fn install_rejects_a_line_break_without_writing_files() {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let exe = binary_in(tmp.path(), "newline\npath", BINARIES[0]);
    let output = fail(
        Command::new(exe)
            .env("XDG_DATA_HOME", &data)
            .args(["launcher", "install"]),
    );
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains("line break"), "{error}");
    assert!(!data.exists());
}

#[cfg(feature = "ui")]
#[test]
fn install_and_remove_register_the_song_type_and_refresh_both_caches() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let tools = dir.join("bin");
    fs::create_dir(&tools).unwrap();
    for tool in ["update-mime-database", "update-desktop-database"] {
        let path = tools.join(tool);
        fs::write(&path, "#!/bin/sh\nprintf '%s\\n' \"$1\" >> cache-updates\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let data = dir.join("data");
    let refreshed = format!("{0}/mime\n{0}/applications\n", data.display());
    let log = dir.join("cache-updates");
    run(ff(dir, &["launcher", "install"]).env("PATH", &tools));
    let package = fs::read_to_string(data.join(MIME)).unwrap();
    for line in [
        "<mime-type type=\"application/x-fast-forward-project\">",
        "<comment>Fast Forward song</comment>",
        "<glob pattern=\"*.ffp\"/>",
        "<sub-class-of type=\"application/json\"/>",
        "<generic-icon name=\"fast-forward\"/>",
        "<icon name=\"fast-forward\"/>",
    ] {
        assert!(package.lines().any(|actual| actual.trim() == line));
    }
    assert_eq!(fs::read_to_string(&log).unwrap(), refreshed);

    let unrelated = data.join("applications/other.desktop");
    fs::write(&unrelated, "other app").unwrap();
    run(ff(dir, &["launcher", "remove"]).env("PATH", &tools));
    for file in [DESKTOP, ICON, MIME] {
        assert!(!data.join(file).exists(), "still installed: {file}");
    }
    assert_eq!(fs::read_to_string(log).unwrap(), refreshed.repeat(2));
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "other app");
    let output: Value =
        serde_json::from_str(&run(&mut ff(dir, &["launcher", "remove", "--json"]))).unwrap();
    assert_eq!(
        output,
        json!({"removed": false, "missing_tools": ["update-mime-database", "update-desktop-database"]})
    );
}

#[cfg(feature = "ui")]
#[test]
fn install_falls_back_to_home_when_xdg_data_home_is_unset_or_relative() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let data = dir.join("home/.local/share");
    for relative in [false, true] {
        let mut command = ff(dir, &["launcher", "install"]);
        if relative {
            command.env("XDG_DATA_HOME", "not-absolute");
        } else {
            command.env_remove("XDG_DATA_HOME");
        }
        run(&mut command);
        assert!(data.join(DESKTOP).is_file());
        assert!(data.join(ICON).is_file());
        assert!(data.join(MIME).is_file());
        assert!(!dir.join("not-absolute").exists());
        fs::remove_dir_all(&data).unwrap();
    }
}

#[test]
fn catalog_lists_launcher_commands_as_session_commands() {
    let tmp = tempdir().unwrap();
    let output = run(&mut ff(tmp.path(), &["commands", "--json"]));
    let output: Value = serde_json::from_str(&output).unwrap();
    for name in ["launcher install", "launcher remove"] {
        assert!(
            output["commands"].as_array().unwrap().iter().any(|spec| {
                spec["name"] == name && spec["kind"] == "session" && spec["undoable"] == false
            }),
            "missing session command {name}"
        );
    }
}

#[cfg(not(feature = "ui"))]
#[test]
fn a_headless_binary_refuses_to_change_launcher_files() {
    let tmp = tempdir().unwrap();
    for binary in BINARIES {
        for verb in ["install", "remove"] {
            let output = fail(&mut launcher_client(
                binary,
                tmp.path(),
                &["launcher", verb],
            ));
            assert_eq!(
                String::from_utf8(output.stderr).unwrap(),
                "error: this build has no window, so there is nothing to launch.\n"
            );
            assert!(!tmp.path().join("data").exists());
        }
    }
}
