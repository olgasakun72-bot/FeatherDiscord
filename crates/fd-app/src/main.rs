// В релизе это GUI-приложение: консольное окно Windows не нужно и выглядит как
// ошибка сборки. В debug консоль остаётся, иначе не видно логов.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Точка входа FeatherDiscord.
//!
//! Раскладка как в Discord: рейл серверов, каналы, лента, участники и панель
//! пользователя. Данные — из Discord, если есть токен бота, иначе демо.

mod devices;
mod root;
mod screens;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui::prelude::*;
use gpui_platform::application;

use crate::root::Root;

fn main() {
    application().run(|cx: &mut App| {
        // Шрифт интерфейса — часть «похоже на Discord»: системный DejaVu
        // выдаёт самодельный клиент с первого экрана.
        fd_ui::fonts::install(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("FeatherDiscord".into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(Root::new);
                // Курсор сразу в композере: открыл — и печатаешь.
                let focus = view.read(cx).focus_handle();
                window.focus(&focus, cx);
                view
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
