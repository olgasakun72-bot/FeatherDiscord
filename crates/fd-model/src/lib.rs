//! Доменные типы FeatherDiscord.
//!
//! Крейт намеренно не знает ни про GPUI, ни про сеть: сюда же в M1 будут
//! раскладываться gateway-события Discord, отсюда же данные пойдут в SQLite-кэш
//! и в плагинный API.

use serde::{Deserialize, Serialize};

pub mod demo;

/// Snowflake-идентификатор Discord. Для M0 достаточно u64.
pub type Id = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: Id,
    pub name: String,
    /// Цвет фона аватара, 0xRRGGBB.
    pub accent: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Text,
    Voice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Id,
    pub name: String,
    pub kind: ChannelKind,
    pub unread: u32,
    pub mentions: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guild {
    pub id: Id,
    pub name: String,
    /// 1–3 символа для иконки в рейле серверов.
    pub short: String,
    pub accent: u32,
    pub unread: u32,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Delivery {
    /// Подтверждено сервером.
    #[default]
    Sent,
    /// Отправлено локально, ждём подтверждения.
    Pending,
    /// Отправка не удалась.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: Id,
    pub channel_id: Id,
    pub author: User,
    pub content: String,
    /// Unix-время в миллисекундах.
    pub sent_at: i64,
    pub edited: bool,
    /// Локальное состояние отправки; по сети не приходит.
    #[serde(skip)]
    pub delivery: Delivery,
}

impl Message {
    /// Подряд идущие сообщения одного автора рисуются без повторного
    /// заголовка — как в Discord.
    pub fn continues(&self, previous: &Message) -> bool {
        self.author.id == previous.author.id && self.sent_at - previous.sent_at < 5 * 60 * 1000
    }
}

/// Сгруппировано ли сообщение `index` с предыдущим (см. [`Message::continues`]).
pub fn is_grouped(messages: &[Message], index: usize) -> bool {
    match index.checked_sub(1).and_then(|prev| messages.get(prev)) {
        Some(previous) => messages[index].continues(previous),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(author: Id, sent_at: i64) -> Message {
        Message {
            id: 1,
            channel_id: 1,
            author: User {
                id: author,
                name: "test".into(),
                accent: 0,
            },
            content: String::new(),
            sent_at,
            edited: false,
            delivery: Delivery::Sent,
        }
    }

    #[test]
    fn same_author_within_five_minutes_is_grouped() {
        let a = msg(1, 1_000_000);
        assert!(msg(1, 1_000_000 + 60_000).continues(&a));
        assert!(!msg(2, 1_000_000 + 60_000).continues(&a));
        assert!(!msg(1, 1_000_000 + 301_000).continues(&a));
    }

    #[test]
    fn first_message_is_never_grouped() {
        let messages = vec![msg(1, 0), msg(1, 1)];
        assert!(!is_grouped(&messages, 0));
        assert!(is_grouped(&messages, 1));
    }
}
