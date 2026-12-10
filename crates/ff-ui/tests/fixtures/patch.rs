use egui::{Key, vec2};
use egui_kittest::Harness;
use ff_core::Command;
use ff_engine::{Session, SessionHandle, audio::AudioOptions};
use ff_ui::{App, UiOptions};

pub(super) fn session() -> SessionHandle {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("start a device-free live session");
    execute(&handle, "track add", &[]);
    handle
}

pub(super) fn execute(handle: &SessionHandle, name: &str, args: &[&str]) {
    let command = Command::parse_text(name, args).expect("valid fixture command");
    handle
        .execute(command.into())
        .result
        .expect("successful fixture command");
}

pub(super) fn frame(handle: &SessionHandle) -> Harness<'static> {
    let handle = handle.clone();
    let mut app = None;
    Harness::builder()
        .with_size(vec2(940.0, 760.0))
        .build_ui(move |ui| {
            let options = UiOptions {
                parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                controller: None,
            };
            app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options))
                .show(ui);
        })
}

pub(super) fn press(ui: &mut Harness<'_>, key: Key) {
    ui.key_press(key);
    ui.step();
}
