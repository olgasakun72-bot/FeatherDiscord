//! Экраны вне чата: знакомство, вход, регистрация, настройки.
//!
//! Здесь только внешний вид: ни состояния, ни обработчиков. Обработчики
//! вешает `root`, потому что им нужен `Context`.

use fd_ui::theme;
use gpui::{Div, FontWeight, div, prelude::*, px, rgb};

/// Ширина карточки: у Discord окно входа примерно такое же по пропорциям.
pub const CARD_WIDTH: f32 = 460.0;

pub fn backdrop() -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::bg())
}

pub fn card() -> Div {
    div()
        .w(px(CARD_WIDTH))
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(32.))
        .rounded_md()
        .bg(theme::sidebar())
}

pub fn title(text: &str) -> Div {
    div()
        .text_2xl()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::TEXT))
        .child(text.to_string())
}

pub fn subtitle(text: &str) -> Div {
    div()
        .text_sm()
        .line_height(px(20.))
        .text_color(rgb(theme::MUTED))
        .child(text.to_string())
}

pub fn body(text: &str) -> Div {
    div()
        .text_sm()
        .line_height(px(20.))
        .text_color(rgb(theme::BODY))
        .whitespace_normal()
        .child(text.to_string())
}

pub fn label(text: &str) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::MUTED))
        .child(text.to_string())
}

/// Поле ввода: рамка подсвечивается, когда в него печатают.
pub fn field(value: &str, placeholder: &str, active: bool) -> Div {
    let empty = value.is_empty();
    div()
        .w_full()
        .h(px(40.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded_md()
        .bg(rgb(theme::RAIL))
        .border_1()
        .border_color(rgb(if active {
            theme::ACCENT
        } else {
            theme::DIVIDER
        }))
        .text_sm()
        .text_color(rgb(if empty { theme::MUTED } else { theme::TEXT }))
        .child(if empty {
            placeholder.to_string()
        } else {
            value.to_string()
        })
}

pub fn primary(label: &str) -> Div {
    div()
        .w_full()
        .h(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(rgb(theme::ACCENT))
        .cursor_pointer()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::ON_ACCENT))
        .hover(|style| style.bg(rgb(theme::ACCENT_HOVER)))
        .child(label.to_string())
}

pub fn ghost(label: &str) -> Div {
    div()
        .h(px(36.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .text_color(rgb(theme::MUTED))
        .hover(|style| style.bg(rgb(theme::HOVER)).text_color(rgb(theme::TEXT)))
        .child(label.to_string())
}

pub fn link(label: &str) -> Div {
    div()
        .cursor_pointer()
        .text_sm()
        .text_color(rgb(theme::LINK))
        .hover(|style| style.text_color(rgb(theme::LINK_HOVER)))
        .child(label.to_string())
}

pub fn error(text: &str) -> Div {
    div()
        .text_sm()
        .line_height(px(20.))
        .text_color(rgb(theme::ERROR))
        .whitespace_normal()
        .child(text.to_string())
}

/// Пункт списка: маркер и текст.
pub fn bullet(text: &str) -> Div {
    div()
        .flex()
        .gap(px(8.))
        .child(div().text_sm().text_color(rgb(theme::ONLINE)).child("•"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .line_height(px(20.))
                .text_color(rgb(theme::BODY))
                .whitespace_normal()
                .child(text.to_string()),
        )
}

pub fn buttons() -> Div {
    div().w_full().flex().items_center().gap(px(8.))
}

/// Колонка навигации в настройках: тёмная, как левая панель в Discord.
pub fn nav_column() -> Div {
    div()
        .w(px(218.))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px_2()
        .py_4()
        .bg(theme::sidebar())
}

/// Заголовок группы в навигации: «НАСТРОЙКИ ПОЛЬЗОВАТЕЛЯ» и подобные.
pub fn nav_header(text: &str) -> Div {
    div()
        .px_3()
        .pt(px(16.))
        .pb(px(4.))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::MUTED))
        .child(text.to_string())
}

pub fn nav_item(label: &str, active: bool) -> Div {
    div()
        .w_full()
        .h(px(32.))
        .px_3()
        .flex()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .text_color(rgb(if active { theme::TEXT } else { theme::MUTED }))
        .bg(rgb(if active { theme::ACTIVE } else { theme::SIDEBAR }))
        .hover(|style| style.bg(rgb(theme::HOVER)).text_color(rgb(theme::TEXT)))
        .child(label.to_string())
}

/// Рабочая область настроек справа от навигации.
pub fn settings_panel() -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(32.))
        .py(px(28.))
        .bg(theme::bg())
}

/// Строка настройки: название слева, значение справа — как в Discord.
pub fn setting_row(label: &str, value: &str) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .px_4()
        .py(px(10.))
        .rounded_md()
        .bg(theme::sidebar())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(rgb(theme::TEXT))
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_sm()
                .text_color(rgb(theme::MUTED))
                .child(value.to_string()),
        )
}
