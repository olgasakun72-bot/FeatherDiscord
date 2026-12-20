//! Типы Discord и перевод их в доменные типы `fd-model`.
//!
//! Здесь же живёт разбор времени: Discord отдаёт ISO-8601
//! (`2026-12-19T22:05:42.123000+00:00`), а UI рисует `HH:MM` по unix-времени.
//! Тянуть ради этого `chrono` — лишние 300 КБ в бинаре, поэтому разбор свой,
//! покрытый тестами.

use fd_model::{Channel, ChannelKind, Delivery, Guild, Id, Message, User};
use serde::Deserialize;

/// Палитра аватаров: цвет выбирается по id, поэтому у пользователя он всегда
/// один и тот же — как в Discord.
pub const ACCENTS: [u32; 8] = [
    0x5865f2, 0x3ba55d, 0xeb459e, 0xfaa61a, 0x00b0f4, 0xed4245, 0x9b59b6, 0x1abc9c,
];

#[derive(Debug, Clone, Deserialize)]
pub struct RawUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    #[serde(default)]
    pub bot: bool,
}

impl RawUser {
    pub fn display_name(&self) -> String {
        self.global_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.username.clone())
    }

    pub fn to_model(&self) -> Option<User> {
        Some(User {
            id: self.id.parse().ok()?,
            name: self.display_name(),
            accent: accent_for(self.id.as_bytes()),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawGuild {
    pub id: String,
    /// У недоступных серверов имени может не быть — такой сервер покажем как «Сервер».
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawChannel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 0 — текст, 2 — голос, 4 — категория, 5 — объявления.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub position: i32,
}

impl RawChannel {
    pub fn to_model(&self) -> Option<Channel> {
        let kind = match self.kind {
            0 | 5 => ChannelKind::Text,
            2 => ChannelKind::Voice,
            _ => return None,
        };
        Some(Channel {
            id: self.id.parse().ok()?,
            name: self.name.clone(),
            kind,
            unread: 0,
            mentions: 0,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawMessage {
    pub id: String,
    pub channel_id: String,
    #[serde(default)]
    pub content: String,
    pub timestamp: String,
    pub author: RawUser,
    #[serde(default)]
    pub edited_timestamp: Option<String>,
}

impl RawMessage {
    pub fn to_model(&self) -> Option<Message> {
        Some(Message {
            id: self.id.parse().ok()?,
            channel_id: self.channel_id.parse().ok()?,
            author: self.author.to_model()?,
            content: self.content.clone(),
            sent_at: parse_timestamp(&self.timestamp)?,
            edited: self.edited_timestamp.is_some(),
            delivery: Delivery::Sent,
        })
    }
}

/// Цвет по id: у одного и того же пользователя он не меняется между запусками.
pub fn accent_for(seed: &[u8]) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in seed {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    ACCENTS[(hash % ACCENTS.len() as u32) as usize]
}

/// 1–2 символа для иконки сервера.
pub fn short_name(name: &str) -> String {
    let mut out = String::new();
    for word in name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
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
    out
}

pub fn guild_from_raw(raw: &RawGuild, channels: &[RawChannel]) -> Option<Guild> {
    let id: Id = raw.id.parse().ok()?;
    let mut channels: Vec<Channel> = channels.iter().filter_map(RawChannel::to_model).collect();
    channels.sort_by_key(|channel| (channel.kind == ChannelKind::Voice, channel.id));

    // Сервер без имени (бывает у недоступных) не должен выглядеть пустой
    // иконкой без буквы.
    let name = if raw.name.trim().is_empty() {
        "Сервер".to_string()
    } else {
        raw.name.clone()
    };

    Some(Guild {
        id,
        short: short_name(&name),
        name,
        accent: accent_for(raw.id.as_bytes()),
        unread: 0,
        channels,
    })
}

/// ISO-8601 → unix-миллисекунды. `None`, если формат незнакомый: лучше потерять
/// время у одного сообщения, чем уронить ленту.
pub fn parse_timestamp(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once('T').or_else(|| text.split_once(' '))?;

    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;

    let (time, offset_seconds) = split_offset(rest)?;

    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let seconds_text = time_parts.next()?;

    let (whole, fraction) = match seconds_text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (seconds_text, ""),
    };
    let second: i64 = whole.parse().ok()?;
    let millis: i64 = if fraction.is_empty() {
        0
    } else {
        let digits: String = fraction.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
        let mut value: i64 = digits.parse().ok()?;
        for _ in digits.len()..3 {
            value *= 10;
        }
        value
    };

    let days = days_from_civil(year, month, day);
    Some(
        days * 86_400_000
            + hour * 3_600_000
            + minute * 60_000
            + second * 1_000
            + millis
            - offset_seconds as i64 * 1_000,
    )
}

/// Отделяет `+03:00`/`Z` от времени и возвращает смещение в секундах.
fn split_offset(rest: &str) -> Option<(&str, i32)> {
    if let Some(time) = rest.strip_suffix('Z') {
        return Some((time, 0));
    }

    let index = rest.rfind(['+', '-'])?;
    if index == 0 {
        return None;
    }

    let (time, offset) = rest.split_at(index);
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let digits = &offset[1..];
    let (hours, minutes) = digits.split_once(':')?;
    let seconds = hours.parse::<i32>().ok()? * 3_600 + minutes.parse::<i32>().ok()? * 60;
    Some((time, sign * seconds))
}

/// Дни с 1970-01-01 по гражданской дате (алгоритм Говарда Хиннанта).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = ((month + 9) % 12) as i64;
    let day_of_year = (153 * month_prime + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_without_name_still_has_label() {
        let raw = RawGuild {
            id: "42".to_string(),
            name: String::new(),
        };
        let guild = guild_from_raw(&raw, &[]).expect("сервер без имени");
        assert_eq!(guild.name, "Сервер");
        assert_eq!(guild.short, "С");
    }

    #[test]
    fn parses_discord_timestamp() {
        assert_eq!(
            parse_timestamp("2026-12-19T22:05:42.000000+00:00"),
            Some(1_797_717_942_000)
        );
        assert_eq!(
            parse_timestamp("2026-12-19T22:05:42.500000+00:00"),
            Some(1_797_717_942_500)
        );
    }

    #[test]
    fn parses_zulu_and_offsets() {
        assert_eq!(
            parse_timestamp("2026-01-01T00:00:00Z"),
            Some(1_767_225_600_000)
        );
        // 12:00+03:00 — это 09:00 UTC.
        assert_eq!(
            parse_timestamp("2024-02-29T12:00:00+03:00"),
            Some(1_709_197_200_000)
        );
    }

    #[test]
    fn unknown_timestamp_is_none() {
        assert_eq!(parse_timestamp("вчера"), None);
        assert_eq!(parse_timestamp(""), None);
    }

    #[test]
    fn channel_kinds_map_to_text_and_voice() {
        let text = RawChannel {
            id: "1".into(),
            name: "общий".into(),
            kind: 0,
            position: 0,
        };
        assert_eq!(text.to_model().expect("канал").kind, ChannelKind::Text);

        let voice = RawChannel {
            id: "2".into(),
            name: "Голосовой".into(),
            kind: 2,
            position: 1,
        };
        assert_eq!(voice.to_model().expect("канал").kind, ChannelKind::Voice);

        // Категории в сайдбар не попадают.
        let category = RawChannel {
            id: "3".into(),
            name: "Текстовые".into(),
            kind: 4,
            position: 2,
        };
        assert!(category.to_model().is_none());
    }

    #[test]
    fn message_maps_to_model() {
        let raw: RawMessage = serde_json::from_str(
            r#"{
                "id": "1",
                "channel_id": "2",
                "content": "привет",
                "timestamp": "2026-12-19T22:05:42.000000+00:00",
                "author": {"id": "42", "username": "kira", "global_name": "Кира"}
            }"#,
        )
        .expect("сообщение");

        let message = raw.to_model().expect("в модель");
        assert_eq!(message.content, "привет");
        assert_eq!(message.author.name, "Кира");
        assert_eq!(message.sent_at, 1_797_717_942_000);
        assert!(!message.edited);
    }

    #[test]
    fn accent_is_stable_for_same_id() {
        assert_eq!(accent_for(b"42"), accent_for(b"42"));
        assert!(ACCENTS.contains(&accent_for(b"42")));
    }

    #[test]
    fn short_name_takes_two_words() {
        assert_eq!(short_name("Feather Discord"), "FD");
        assert_eq!(short_name("rust"), "R");
    }
}
