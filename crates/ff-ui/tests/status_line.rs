//! The top line stays in its slots as the window and transport change.
#![forbid(unsafe_code)]

use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use ff_engine::{Session, audio::AudioOptions};
use ff_ui::{App, UiOptions};

#[test]
fn the_window_keeps_the_horizontal_master_meter_at_the_right() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut app = None;
    let mut harness = Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .build_ui(|ui| {
            app.get_or_insert_with(|| {
                App::new(
                    ui.ctx(),
                    handle.clone(),
                    UiOptions {
                        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                    },
                )
            })
            .show(ui);
        });
    for width in [940.0, 480.0, 240.0] {
        harness.set_size(vec2(width, 600.0)).step();
        let meter = harness.get_by_label("Master meter").rect();
        assert!(meter.width() > 2.0 * meter.height() && meter.bottom() < 40.0);
        assert!(
            (0.0..=16.0).contains(&(width - meter.right())),
            "{width}: {meter:?}"
        );
    }
}
