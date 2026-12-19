//! Демо-данные для M0.
//!
//! Смысл — открыть окно и получить полноценный экран чата без токена и без
//! сети: так можно мерить память, старт и скролл ещё до того, как появится
//! gateway-клиент.

use crate::{Channel, ChannelKind, Delivery, Guild, Id, Message, User};

const AUTHORS: &[(&str, u32)] = &[
    ("Кира", 0x5865f2),
    ("m4x", 0x3ba55d),
    ("Аня Соколова", 0xeb459e),
    ("dmitry", 0xfaa61a),
    ("Nelly", 0x00b0f4),
];

const LINES: &[&str] = &[
    "привет",
    "кто-нибудь уже пробовал Phoenix? стартует мгновенно",
    "у меня 58 МБ в простое, старый клиент жрал 700",
    "нам нужен такой же, только с плагинами",
    "давайте начнём с виртуального списка, а не с тем",
    "список сообщений — это 80% ощущения скорости, остальное косметика",
    "ага, поэтому и не тащим сюда Chromium",
    "скинул макет в #design",
    "кстати, DAVE обязателен с первого марта, без него голос не заведётся",
    "тогда voice — отдельный этап, сначала текст",
    "плюсую",
    "кто возьмёт на себя markdown и эмодзи?",
    "я могу, но нужен шейпинг текста на GPU, иначе на 10k сообщений будет слайд-шоу",
    "и LRU-атлас для аватаров, иначе память утечёт за час",
    "ок, оформляю задачи",
    "длинное сообщение для проверки переноса: если строка не влезает по ширине, она должна переноситься внутри своего сообщения, а не растягивать всю колонку и не ломать скролл — это первое, что отваливается в самодельных клиентах",
];

/// Простой LCG: демо должно быть детерминированным, `rand` тут не нужен.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() as usize) % bound.max(1)
    }
}

/// Я сам. В M1 будет подменяться данными из `/users/@me`.
pub fn me() -> User {
    User {
        id: 0,
        name: "вы".into(),
        accent: 0x5865f2,
    }
}

pub fn guilds() -> Vec<Guild> {
    let design = vec![
        Channel {
            id: 101,
            name: "общий".into(),
            kind: ChannelKind::Text,
            unread: 0,
            mentions: 0,
        },
        Channel {
            id: 102,
            name: "производительность".into(),
            kind: ChannelKind::Text,
            unread: 12,
            mentions: 3,
        },
        Channel {
            id: 103,
            name: "плагины".into(),
            kind: ChannelKind::Text,
            unread: 4,
            mentions: 0,
        },
        Channel {
            id: 104,
            name: "design".into(),
            kind: ChannelKind::Text,
            unread: 0,
            mentions: 0,
        },
        Channel {
            id: 105,
            name: "Голосовой".into(),
            kind: ChannelKind::Voice,
            unread: 0,
            mentions: 0,
        },
    ];

    vec![
        Guild {
            id: 1,
            name: "FeatherDiscord".into(),
            short: "FD".into(),
            accent: 0x5865f2,
            unread: 16,
            channels: design,
        },
        Guild {
            id: 2,
            name: "Rust Headless".into(),
            short: "RH".into(),
            accent: 0x3ba55d,
            unread: 2,
            channels: vec![
                Channel {
                    id: 201,
                    name: "general".into(),
                    kind: ChannelKind::Text,
                    unread: 2,
                    mentions: 0,
                },
                Channel {
                    id: 202,
                    name: "llm".into(),
                    kind: ChannelKind::Text,
                    unread: 0,
                    mentions: 0,
                },
            ],
        },
        Guild {
            id: 3,
            name: "GPUI".into(),
            short: "GP".into(),
            accent: 0xeb459e,
            unread: 0,
            channels: vec![Channel {
                id: 301,
                name: "showcase".into(),
                kind: ChannelKind::Text,
                unread: 0,
                mentions: 0,
            }],
        },
        Guild {
            id: 4,
            name: "Местные".into(),
            short: "М".into(),
            accent: 0xfaa61a,
            unread: 0,
            channels: vec![Channel {
                id: 401,
                name: "флудилка".into(),
                kind: ChannelKind::Text,
                unread: 0,
                mentions: 0,
            }],
        },
    ]
}

/// `count` сообщений с разной длиной и разными авторами — чтобы проверить
/// виртуализацию, перенос строк и LRU-кэш аватаров.
pub fn messages(channel_id: Id, count: usize) -> Vec<Message> {
    let mut rng = Lcg(0x5eed_1234 ^ channel_id);
    let mut out = Vec::with_capacity(count);
    // Фиксированное «сейчас», чтобы демо не зависело от часов.
    let mut sent_at = 1_766_000_000_000_i64;

    for index in 0..count {
        let author_ix = rng.below(AUTHORS.len());
        let (name, accent) = AUTHORS[author_ix];
        sent_at += 1_000 + rng.below(120_000) as i64;

        out.push(Message {
            id: 1_000 + index as u64,
            channel_id,
            author: User {
                id: author_ix as Id,
                name: name.into(),
                accent,
            },
            content: LINES[rng.below(LINES.len())].into(),
            sent_at,
            edited: rng.below(40) == 0,
            delivery: Delivery::Sent,
        });
    }

    out
}
