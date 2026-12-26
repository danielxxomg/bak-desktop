//! Cross-OS GPUI Kit desktop companion binary for `bak` (`wire/v1`).

#[cfg(all(feature = "driver", not(debug_assertions)))]
compile_error!("driver feature is forbidden in release builds");

mod platform;
mod shell;
mod state;
mod views;

use gpui_kit::{AppContext as _, TaskExt as _, TitlebarOptions, WindowOptions, px, size};
use shell::BakShell;

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);

            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("bak Desktop".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(880.0), px(560.0))),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| BakShell::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
