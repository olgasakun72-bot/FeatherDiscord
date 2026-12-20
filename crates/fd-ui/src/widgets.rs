//! Виджеты без состояния: получают данные, возвращают элементы.
//!
//! Метрики и цвета — из официального клиента Discord: высота строки канала 34,
//! аватар в ленте 40, отступ первой строки сообщения 17, имя 16 px semibold,
//! время 12 px. Именно эти числа дают «похоже», а не общая тёмная палитра.
//!
//! Правило: ни одна функция здесь не аллоцирует в цикле отрисовки ничего
//! дороже, чем сам элемент.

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

/// `HH:MM` в UTC. Локальная зона появится вместе с настройками.
pub fn clock(sent_at: i64) -> String {
    let minutes = (sent_at / 60_000).rem_euclid(24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub fn avatar(user: &User, size: f32) -> AnyElement {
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
        .into_any()
}

/// Аватар со значком статуса — как в панели пользователя и списке участников.
pub fn avatar_with_status(user: &User, size: f32, dot: f32) -> AnyElement {
    div()
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .child(avatar(user, size))
        .child(
            div()
                .absolute()
                .top(px(size - dot))
                .left(px(size - dot))
                .size(px(dot))
                .rounded_full()
                .bg(rgb(theme::ONLINE))
                .border_1()
                .border_color(rgb(theme::PANEL)),
        )
        .into_any()
}

/// Иконка сервера в левом рейле: пилюля слева, скругление, значок непрочитанного.
pub fn guild_icon(guild: &Guild, selected: bool) -> AnyElement {
    let unread = guild.unread > 0;

    let pill_height = if selected {
        40.
    } else if unread {
        8.
    } else {
        0.
    };

    let pill = div()
        .w(px(4.))
        .h(px(pill_height))
        .rounded_full()
        .bg(rgb(theme::TEXT));

    let mut icon = div()
        .relative()
        .size(px(48.))
        .flex()
        .items_center()
        .justify_center()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::ON_ACCENT))
        .bg(rgb(guild.accent))
        .child(guild.short.clone());

    icon = if selected {
        icon.rounded_md()
    } else {
        icon.rounded_full()
    };

    if unread && !selected {
        icon = icon.child(
            div()
                .absolute()
                .top(px(34.))
                .left(px(34.))
                .size(px(14.))
                .rounded_full()
                .bg(rgb(theme::BADGE))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::ON_ACCENT))
                .child(count_label(guild.unread)),
        );
    }

    div()
        .w_full()
        .flex()
        .items_center()
        .child(div().w(px(8.)).flex().justify_center().child(pill))
        .child(icon)
        .child(div().w(px(8.)))
        .into_any()
}

/// Кнопка «домой» в рейле — наш логотип вместо иконки Discord.
pub fn home_button(selected: bool) -> AnyElement {
    let pill_height = if selected { 40. } else { 0. };

    div()
        .w_full()
        .flex()
        .items_center()
        .child(
            div()
                .w(px(8.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(4.))
                        .h(px(pill_height))
                        .rounded_full()
                        .bg(rgb(theme::TEXT)),
                ),
        )
        .child(
            div()
                .size(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(rgb(if selected {
                    theme::ACCENT
                } else {
                    theme::RAIL_ICON
                }))
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::ON_ACCENT))
                .child("F"),
        )
        .child(div().w(px(8.)))
        .into_any()
}

/// Разделитель между «домом» и списком серверов.
pub fn rail_divider() -> AnyElement {
    div()
        .w(px(32.))
        .h(px(2.))
        .rounded_full()
        .bg(rgb(theme::RAIL_ICON))
        .into_any()
}

fn count_label(count: u32) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

/// Заголовок группы каналов: «ТЕКСТОВЫЕ КАНАЛЫ ».
pub fn section_label(text: &str) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(2.))
        .px_2()
        .pt(px(16.))
        .pb(px(4.))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::MUTED))
        .hover(|style| style.text_color(rgb(theme::TEXT)))
        .child("▾")
        .child(text.to_string())
        .into_any()
}

/// Строка канала в сайдбаре.
pub fn channel_row(channel: &Channel, selected: bool) -> AnyElement {
    let glyph = match channel.kind {
        ChannelKind::Text => "#",
        ChannelKind::Voice => "▸",
    };

    let unread = channel.unread > 0 || channel.mentions > 0;
    let name_color = if selected || unread {
        theme::TEXT
    } else {
        theme::MUTED
    };

    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(theme::CHANNEL_HEIGHT))
        .px_2()
        .rounded_md()
        .bg(rgb(if selected {
            theme::ACTIVE
        } else {
            theme::SIDEBAR
        }))
        .hover(|style| {
            style.bg(rgb(if selected {
                theme::ACTIVE
            } else {
                theme::HOVER
            }))
        })
        .child(
            div()
                .w(px(16.))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .text_base()
                .text_color(rgb(theme::MUTED))
                .child(glyph),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_base()
                .text_color(rgb(name_color))
                .child(channel.name.clone()),
        );

    if channel.mentions > 0 {
        row = row.child(
            div()
                .px(px(6.))
                .rounded_full()
                .bg(rgb(theme::BADGE))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::ON_ACCENT))
                .child(count_label(channel.mentions)),
        );
    } else if unread && !selected {
        row = row.child(div().size(px(8.)).rounded_full().bg(rgb(theme::TEXT)));
    }

    row.into_any()
}

/// Одно сообщение в ленте. `grouped` — сообщение продолжает блок того же автора.
pub fn message_row(message: &Message, grouped: bool) -> AnyElement {
    let mut row = div()
        .w_full()
        .flex()
        .gap(px(16.))
        .px_4()
        .pt(if grouped { px(1.) } else { px(17.) })
        .pb(px(2.))
        .hover(|style| style.bg(rgb(theme::HOVER)));

    if grouped {
        // Отступ вместо аватара, чтобы текст не прыгал влево.
        row = row.child(div().w(px(theme::AVATAR_SIZE)).flex_shrink_0());
    } else {
        row = row.child(avatar(&message.author, theme::AVATAR_SIZE));
    }

    let mut body = div().flex().flex_col().flex_1().min_w_0();

    if !grouped {
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .text_base()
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

    // 16 px текста при интерлиньяже 22 — как в Discord: без этого строки
    // липнут друг к другу и лента выглядит плотнее, чем должна.
    body = body.child(
        div()
            .text_base()
            .line_height(px(22.))
            .text_color(rgb(theme::BODY))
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

/// Разделитель дня в ленте: тонкая линия, подпись, линия.
pub fn date_divider(label: &str) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .px_4()
        .pt(px(24.))
        .pb(px(8.))
        .child(div().flex_1().h(px(1.)).bg(rgb(theme::ACTIVE)))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::MUTED))
                .child(label.to_string()),
        )
        .child(div().flex_1().h(px(1.)).bg(rgb(theme::ACTIVE)))
        .into_any()
}

/// «19 декабря 2026 г.» — так дата выглядит в Discord на русском.
pub fn date_label(sent_at: i64) -> String {
    let (year, month, day) = civil_from_days(sent_at.div_euclid(86_400_000));
    let month_name = match month {
        1 => "января",
        2 => "февраля",
        3 => "марта",
        4 => "апреля",
        5 => "мая",
        6 => "июня",
        7 => "июля",
        8 => "августа",
        9 => "сентября",
        10 => "октября",
        11 => "ноября",
        _ => "декабря",
    };
    format!("{day} {month_name} {year} г.")
}

/// Обратный к `days_from_civil`: дни с 1970-01-01 → дата.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = (if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Участник в правой колонке.
pub fn member_row(user: &User) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .px_2()
        .py(px(6.))
        .rounded_md()
        .hover(|style| style.bg(rgb(theme::HOVER)))
        .child(avatar_with_status(user, 32., 10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_base()
                .text_color(rgb(theme::MUTED))
                .child(user.name.clone()),
        )
        .into_any()
}

/// Панель пользователя внизу сайдбара: кто я, микрофон, звук, настройки.
pub fn user_panel(me: &User) -> AnyElement {
    div()
        .w_full()
        .h(px(theme::PANEL_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .px_2()
        .bg(rgb(theme::PANEL))
        .child(avatar_with_status(me, 32., 10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::TEXT))
                        .child(me.name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::MUTED))
                        .child("в сети"),
                ),
        )
        .child(panel_button(mic_icon()))
        .child(panel_button(headphones_icon()))
        .child(panel_button("⚙".to_string()))
        .into_any()
}

fn panel_button(content: impl IntoElement) -> AnyElement {
    div()
        .size(px(32.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .hover(|style| style.bg(rgb(theme::HOVER)))
        .child(content)
        .into_any()
}

/// Микрофон рисуем из двух прямоугольников: эмодзи и шрифтовые иконки на Linux
/// выглядят по-разному, а форма должна быть одинаковой везде.
fn mic_icon() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(
            div()
                .w(px(6.))
                .h(px(9.))
                .rounded_full()
                .border_1()
                .border_color(rgb(theme::MUTED)),
        )
        .child(div().w(px(10.)).h(px(1.)).bg(rgb(theme::MUTED)))
        .into_any()
}

fn headphones_icon() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(1.))
        .child(
            div()
                .w(px(12.))
                .h(px(6.))
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::MUTED)),
        )
        .child(
            div()
                .w(px(12.))
                .flex()
                .justify_between()
                .child(div().w(px(2.)).h(px(4.)).rounded_full().bg(rgb(theme::MUTED)))
                .child(div().w(px(2.)).h(px(4.)).rounded_full().bg(rgb(theme::MUTED))),
        )
        .into_any()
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

    #[test]
    fn dates_are_formatted_like_discord() {
        assert_eq!(date_label(0), "1 января 1970 г.");
        // 2026-12-19T22:05:42Z
        assert_eq!(date_label(1_797_717_942_000), "19 декабря 2026 г.");
    }

    #[test]
    fn badges_are_capped() {
        assert_eq!(count_label(3), "3");
        assert_eq!(count_label(120), "99+");
    }
}
