use egui::{Key, Rect, Shape, vec2};
use egui_kittest::Harness;
use ff_core::Command;
use ff_engine::{Session, SessionHandle, audio::AudioOptions};
use ff_ui::{App, Palette, UiOptions};

pub(super) fn session() -> SessionHandle {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("device-free test session starts");
    execute(&handle, "track add", &[]);
    handle
}

pub(super) fn execute(handle: &SessionHandle, name: &str, args: &[&str]) {
    let command = Command::parse_text(name, args).expect("fixture command is valid");
    handle
        .execute(command.into())
        .result
        .expect("fixture command succeeds");
}

pub(super) fn frame(handle: &SessionHandle) -> Harness<'static, Option<App>> {
    frame_with(handle, |app| app)
}

pub(super) fn frame_with(
    handle: &SessionHandle,
    configure: impl Fn(App) -> App + 'static,
) -> Harness<'static, Option<App>> {
    frame_at_scale(handle, 1.0, configure)
}

pub(super) fn frame_at_scale(
    handle: &SessionHandle,
    pixels_per_point: f32,
    configure: impl Fn(App) -> App + 'static,
) -> Harness<'static, Option<App>> {
    let handle = handle.clone();
    Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .with_pixels_per_point(pixels_per_point)
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                let options = UiOptions {
                    parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                    controller: None,
                };
                app.get_or_insert_with(|| configure(App::new(ui.ctx(), handle.clone(), options)))
                    .show(ui);
            },
            None,
        )
}

pub(super) fn focus_roll(harness: &mut Harness<'_, Option<App>>) {
    for key in [Key::Tab, Key::Enter] {
        harness.key_press(key);
        harness.step();
    }
}

pub(super) fn notes_painted<'a>(
    harness: &'a Harness<'_, Option<App>>,
) -> impl Iterator<Item = Rect> + 'a {
    let colour = Palette::default().track_colour("t1");
    harness
        .output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == colour
                    && rect.stroke.width > 0.0
                    // A selected stem is also outlined, but is 3 px wide and ends at its clip.
                    && !((rect.rect.width() - 3.0).abs() < 0.01
                        && (rect.rect.bottom() - clipped.clip_rect.bottom()).abs() < 0.01) =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
}
