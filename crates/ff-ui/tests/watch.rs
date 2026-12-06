//! Appearance changes must arrive without a display or a polling loop.
#![forbid(unsafe_code)]

use std::{fs, path::Path, sync::mpsc, time::Duration};

use egui::{Color32, FontDefinitions};
use ff_ui::{AppearanceChange, AppearancePaths, AppearanceWatch, desktop_fonts, text_size};

fn next_accent(changes: &mpsc::Receiver<AppearanceChange>) -> Color32 {
    match changes.recv_timeout(Duration::from_secs(1)) {
        Ok(AppearanceChange::Palette(palette)) => palette.accent(),
        other => unreachable!("expected a palette, got {other:?}"),
    }
}

fn write_accent(file: &Path, rgb: &str) -> std::io::Result<()> {
    fs::write(file, format!("accent = #{rgb}\n"))
}

#[test]
fn follows_late_creation_renames_and_in_place_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppearancePaths::in_home(tmp.path());
    let (tx, rx) = mpsc::channel();
    let (_watch, palette, size) = AppearanceWatch::start(paths.clone(), move |change| {
        tx.send(change).ok();
    })
    .unwrap();
    assert_eq!(palette, ff_ui::Palette::default());
    assert_eq!(size, 12.0);
    let theme = paths.colors.parent().unwrap();
    fs::create_dir_all(theme).unwrap();
    write_accent(&paths.colors, "123456").unwrap();
    assert_eq!(next_accent(&rx), Color32::from_rgb(0x12, 0x34, 0x56));
    write_accent(&paths.colors, "fff").unwrap();
    assert_eq!(next_accent(&rx), Color32::WHITE);
    let replacement = theme.join("incoming");
    write_accent(&replacement, "000").unwrap();
    fs::rename(&replacement, &paths.colors).unwrap();
    assert_eq!(next_accent(&rx), Color32::BLACK);
    let staged_dir = tmp.path().join("next-theme");
    fs::create_dir(&staged_dir).unwrap();
    write_accent(&staged_dir.join("colors.toml"), "abc").unwrap();
    fs::rename(theme, tmp.path().join("previous")).unwrap();
    fs::rename(staged_dir, theme).unwrap();
    assert_eq!(next_accent(&rx), Color32::from_rgb(0xaa, 0xbb, 0xcc));
    fs::write(&paths.colors, "accent = \"#ac").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
    write_accent(&paths.colors, "ccc").unwrap();
    assert_eq!(next_accent(&rx), Color32::from_rgb(0xcc, 0xcc, 0xcc));
}

#[test]
fn follows_motion_toggle_even_when_its_parents_arrive_late() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppearancePaths::in_home(tmp.path());
    let toggle = tmp
        .path()
        .join(".local/state/omarchy/toggles/hypr/no-animations.lua");
    assert!(paths.motion_enabled());
    let (tx, rx) = mpsc::channel();
    let (_watch, _, _) = AppearanceWatch::start(paths.clone(), move |change| {
        tx.send(change).ok();
    })
    .unwrap();
    let expect_motion = |enabled| {
        let change = rx.recv_timeout(Duration::from_secs(1));
        assert!(matches!(change, Ok(AppearanceChange::Motion(value)) if value == enabled));
    };

    let parent = toggle.parent().unwrap();
    fs::create_dir_all(parent).unwrap();
    fs::write(&toggle, "").unwrap();
    expect_motion(false);
    assert!(!paths.motion_enabled());
    fs::remove_file(&toggle).unwrap();
    expect_motion(true);

    let staged = parent.join("incoming.lua");
    fs::write(&staged, "").unwrap();
    fs::rename(&staged, &toggle).unwrap();
    expect_motion(false);
    fs::write(&staged, "replacement").unwrap();
    fs::rename(staged, &toggle).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(150)).unwrap_err(),
        mpsc::RecvTimeoutError::Timeout
    );
    fs::rename(parent, tmp.path().join("previous")).unwrap();
    expect_motion(true);
}

#[test]
fn keeps_text_size_while_shell_config_is_truncated() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppearancePaths::in_home(tmp.path());
    fs::create_dir_all(paths.shell.parent().unwrap()).unwrap();
    fs::write(&paths.shell, "[font]\nbase-size = 16\n").unwrap();
    let (tx, rx) = mpsc::channel();
    let (_watch, _, size) = AppearanceWatch::start(paths.clone(), move |change| {
        tx.send(change).ok();
    })
    .unwrap();
    assert_eq!(size, 16.0);

    fs::write(&paths.shell, "").unwrap();
    let change = rx.recv_timeout(Duration::from_millis(150));
    assert!(
        matches!(change, Err(mpsc::RecvTimeoutError::Timeout)),
        "empty config sent an update: {change:?}"
    );
    fs::write(&paths.shell, "[font]\nbase-size = 20\n").unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)),
        Ok(AppearanceChange::Size(20.0))
    ));
    fs::write(&paths.shell, "# No font size is set.\n").unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(1)),
        Ok(AppearanceChange::Size(12.0))
    ));
}

#[test]
fn size_is_bounded_and_invalid_fonts_keep_the_builtin_family() {
    let tmp = tempfile::tempdir().unwrap();
    let shell = tmp.path().join("shell.toml");
    assert_eq!(text_size(&shell), 12.0);
    fs::write(&shell, "[font]\nbase-size = 16\n").unwrap();
    assert_eq!(text_size(&shell), 16.0);
    fs::write(&shell, "[font]\nbase-size = 200\n").unwrap();
    assert_eq!(text_size(&shell), 32.0);
    let fake_font = tmp.path().join("not-a-font.ttf");
    fs::write(&fake_font, "not a font").unwrap();
    assert_eq!(desktop_fonts(Some(&fake_font)), FontDefinitions::default());
}
