//! Виджеты без состояния: получают данные, возвращают элементы.
//!
//! Правило: ни одна функция здесь не аллоцирует в цикле отрисовки ничего
//! дороже, чем сам элемент. Строки приходят по ссылке и клонируются только
//! там, где GPUI требует владения.

use fd_model::{Channel, ChannelKind, Delivery, Guild, Message, User};
use gpui::{AnyElement, FontWeight, SharedString, div, prelude::*, px, rgb};

use crate::theme;

/// 1–2 первые буквы имени — то, что видно в аватаре.
pub fn initials(name: &str) -> SharedString {
    let mut out = String::new();
    for word in name
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .filter(|word| !word.is_empty())
        .take(2)
    {
        if let Some(first) = word.chars().next() {
            out.extend(first.to_uppercase());
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    SharedString::from(out)
}

pub fn avatar(user: &User, size: f32) -> impl IntoElement {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(user.accent))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::ON_ACCENT))
        .child(initials(&user.name))
}

/// `HH:MM` в UTC. Локальная зона появится вместе с настройками в M2.
pub fn clock(sent_at: i64) -> String {
    let minutes = (sent_at / 60_000).rem_euclid(24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Одно сообщение в ленте. `grouped` — сообщение продолжает блок того же автора.
pub fn message_row(message: &Message, grouped: bool) -> AnyElement {
    let mut row = div()
        .w_full()
        .flex()
        .gap_3()
        .px_4()
        .pt(if grouped { px(1.) } else { px(10.) })
        .pb(px(1.))
        .hover(|style| style.bg(rgb(0x1f2023)));

    if grouped {
        // Отступ вместо аватара, чтобы текст не прыгал влево.
        row = row.child(div().w(px(theme::AVATAR_SIZE)).flex_shrink_0());
    } else {
        row = row.child(avatar(&message.author, theme::AVATAR_SIZE));
    }

    let mut body = div().flex().flex_col().flex_1().min_w_0().gap_1();

    if !grouped {
        let mut header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT))
                    .child(message.author.name.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(clock(message.sent_at)),
            );

        if message.edited {
            header = header.child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child("(изменено)"),
            );
        }

        body = body.child(header);
    }

    body = body.child(
        div()
            .text_sm()
            .text_color(rgb(theme::TEXT))
            .whitespace_normal()
            .child(message.content.clone()),
    );

    if message.delivery != Delivery::Sent {
        let label = match message.delivery {
            Delivery::Pending => "отправляется…",
            Delivery::Failed => "не отправлено",
            Delivery::Sent => "",
        };
        body = body.child(
            div()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(label),
        );
    }

    row.child(body).into_any()
}

/// Иконка сервера в левом рейле.
pub fn guild_icon(guild: &Guild, selected: bool) -> impl IntoElement {
    let mut icon = div()
        .size(px(44.))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::ON_ACCENT))
        .bg(rgb(guild.accent));

    icon = if selected {
        icon.rounded_lg()
    } else {
        icon.rounded_full()
    };

    let mut icon = icon.child(guild.short.clone());

    if guild.unread > 0 {
        // Небольшая точка непрочитанного в правом нижнем углу.
        icon = icon.child(
            div()
                .size(px(10.))
                .rounded_full()
                .bg(rgb(theme::TEXT))
                .border_2()
                .border_color(rgb(theme::RAIL)),
        );
    }

    icon
}

/// Строка канала в сайдбаре.
pub fn channel_row(channel: &Channel, selected: bool) -> impl IntoElement {
    let glyph = match channel.kind {
        ChannelKind::Text => "#",
        ChannelKind::Voice => "▸",
    };

    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(if selected {
            theme::surface_active()
        } else {
            theme::sidebar()
        })
        .child(div().text_sm().text_color(rgb(theme::MUTED)).child(glyph))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(rgb(if selected { theme::TEXT } else { theme::MUTED }))
                .child(channel.name.clone()),
        );

    if channel.mentions > 0 {
        row = row.child(badge(channel.mentions));
    } else if channel.unread > 0 {
        row = row.child(div().size(px(6.)).rounded_full().bg(rgb(theme::TEXT)));
    }

    row
}

/// Красный счётчик упоминаний.
pub fn badge(count: u32) -> impl IntoElement {
    let label = if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    };

    div()
        .px_1()
        .rounded_full()
        .bg(rgb(theme::BADGE))
        .text_xs()
        .text_color(rgb(theme::ON_ACCENT))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_take_two_words() {
        assert_eq!(initials("Аня Соколова").to_string(), "АС");
        assert_eq!(initials("m4x").to_string(), "M");
        assert_eq!(initials("").to_string(), "?");
    }

    #[test]
    fn clock_is_zero_padded() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(90 * 60_000), "01:30");
    }
}
