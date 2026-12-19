//! Discord Gateway.
//!
//! M0: здесь только протокольные типы и разбор кадров, чтобы M1 начинался
//! с уже проверенного контракта. Сокет, heartbeat и zlib-stream появятся в M1
//! отдельным коммитом — с тестами на записанных кадрах, без сети в CI.
//!
//! План M1 (по официальной документации Gateway):
//! - `wss://gateway.discord.gg/?v=10&encoding=json&compress=zlib-stream`;
//! - HELLO (op 10) даёт `heartbeat_interval`, дальше heartbeat (op 1) с `s`,
//!   при пропуске ACK — переподключение с RESUME (op 6);
//! - IDENTIFY (op 2) с intents; DISPATCH-кадры (`t`, `s`, `d`) раскладываются
//!   в `fd_model`;
//! - PAYLOAD_TOO_LARGE / INVALID_SESSION обрабатываются как явные ошибки,
//!   а не как «молча переподключимся».

use serde::{Deserialize, Serialize};

/// Опкоды Gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    Dispatch = 0,
    Heartbeat = 1,
    Identify = 2,
    PresenceUpdate = 3,
    VoiceStateUpdate = 4,
    Resume = 6,
    Reconnect = 7,
    RequestGuildMembers = 8,
    InvalidSession = 9,
    Hello = 10,
    HeartbeatAck = 11,
}

impl Op {
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Op::Dispatch,
            1 => Op::Heartbeat,
            2 => Op::Identify,
            3 => Op::PresenceUpdate,
            4 => Op::VoiceStateUpdate,
            6 => Op::Resume,
            7 => Op::Reconnect,
            8 => Op::RequestGuildMembers,
            9 => Op::InvalidSession,
            10 => Op::Hello,
            11 => Op::HeartbeatAck,
            _ => return None,
        })
    }
}

/// Тело HELLO (op 10).
#[derive(Debug, Clone, Deserialize)]
pub struct Hello {
    pub heartbeat_interval: u64,
}

/// Тело READY — то немногое, что нужно клиенту на старте.
#[derive(Debug, Clone, Deserialize)]
pub struct Ready {
    pub session_id: String,
    #[serde(default)]
    pub resume_gateway_url: Option<String>,
    #[serde(default)]
    pub user: Option<ReadyUser>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReadyUser {
    pub id: String,
    pub username: String,
}

/// IDENTIFY (op 2). Пока только то, что реально отправляем в M1.
#[derive(Debug, Clone, Serialize)]
pub struct Identify {
    pub token: String,
    pub intents: u64,
    pub properties: IdentifyProperties,
}

#[derive(Debug, Clone, Serialize)]
pub struct IdentifyProperties {
    pub os: String,
    pub browser: String,
    pub device: String,
}

impl Identify {
    pub fn new(token: impl Into<String>, intents: u64) -> Self {
        Self {
            token: token.into(),
            intents,
            properties: IdentifyProperties {
                os: std::env::consts::OS.to_string(),
                browser: "FeatherDiscord".to_string(),
                device: "FeatherDiscord".to_string(),
            },
        }
    }
}

/// Кадр Gateway: `op` и `d` есть всегда, `s` и `t` — только у DISPATCH.
#[derive(Debug, Clone, Deserialize)]
pub struct Frame {
    pub op: u8,
    #[serde(default)]
    pub d: serde_json::Value,
    #[serde(default)]
    pub s: Option<i64>,
    #[serde(default)]
    pub t: Option<String>,
}

impl Frame {
    pub fn op(&self) -> Option<Op> {
        Op::from_code(self.op)
    }

    /// Разбирает `d` в конкретный тип. Ошибка — это данные, а не паника:
    /// неизвестные события должны доходить до UI как «пока не поддерживаем».
    pub fn body<T: for<'de> Deserialize<'de>>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.d.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hello() {
        let frame: Frame = serde_json::from_str(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#)
            .expect("hello должен разбираться");
        assert_eq!(frame.op(), Some(Op::Hello));
        let hello: Hello = frame.body().expect("тело hello");
        assert_eq!(hello.heartbeat_interval, 41_250);
    }

    #[test]
    fn parses_dispatch_with_sequence() {
        let raw = r#"{
            "op": 0,
            "s": 42,
            "t": "READY",
            "d": {
                "session_id": "abc",
                "resume_gateway_url": "wss://resume.discord.gg",
                "user": {"id": "1", "username": "feather"}
            }
        }"#;
        let frame: Frame = serde_json::from_str(raw).expect("ready должен разбираться");
        assert_eq!(frame.op(), Some(Op::Dispatch));
        assert_eq!(frame.t.as_deref(), Some("READY"));
        assert_eq!(frame.s, Some(42));

        let ready: Ready = frame.body().expect("тело ready");
        assert_eq!(ready.session_id, "abc");
        assert_eq!(ready.user.expect("пользователь").username, "feather");
    }

    #[test]
    fn unknown_op_is_not_a_parse_error() {
        let frame: Frame = serde_json::from_str(r#"{"op":42,"d":{}}"#).expect("кадр");
        assert_eq!(frame.op(), None);
    }
}
