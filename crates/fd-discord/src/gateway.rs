//! Discord Gateway: живая лента событий.
//!
//! Устройство намеренно простое: одно соединение, heartbeat по таймеру,
//! переподключение с экспоненциальной паузой. RESUME не делаем — после
//! переподключения клиент просто дозаливает историю через REST, это дешевле,
//! чем хранить сессию, и не теряет сообщений.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::mpsc::Sender;
use tokio::time::{self, timeout, MissedTickBehavior};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use crate::types::{RawGuild, RawMessage};
use crate::{Event, guild_from_raw};

const URL: &str = "wss://gateway.discord.gg/?v=10&encoding=json";

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// GUILDS | GUILD_VOICE_STATES | GUILD_MESSAGES | DIRECT_MESSAGES | MESSAGE_CONTENT.
///
/// MESSAGE_CONTENT — привилегированный интент: без него Discord отдаёт пустой
/// `content`. Включается в Developer Portal → Bot → Message Content Intent.
pub const MESSAGE_CONTENT: u64 = 1 << 15;

/// GUILDS | GUILD_VOICE_STATES | GUILD_MESSAGES | DIRECT_MESSAGES | MESSAGE_CONTENT.
pub const INTENTS: u64 = (1 << 0) | (1 << 7) | (1 << 9) | (1 << 12) | MESSAGE_CONTENT;

/// Discord закрыл соединение и назвал причину кодом. Отдельный тип нужен,
/// чтобы отличить «выключен привилегированный интент» от «сеть отвалилась»
/// и повести себя по-разному.
#[derive(Debug)]
struct Closed {
    code: u16,
    reason: String,
}

impl std::fmt::Display for Closed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match hint(self.code) {
            Some(hint) => write!(formatter, "код {} — {hint}", self.code),
            None if self.reason.is_empty() => write!(formatter, "код {}", self.code),
            None => write!(formatter, "код {} — {}", self.code, self.reason),
        }
    }
}

impl std::error::Error for Closed {}

/// Коды закрытия gateway из документации Discord, переведённые в действия.
fn hint(code: u16) -> Option<&'static str> {
    Some(match code {
        4000 => "неизвестная ошибка, переподключаюсь",
        4001 => "отправлен неизвестный op-код",
        4002 => "не разобрано событие — это ошибка в клиенте",
        4003 => "кадр отправлен до идентификации",
        4004 => "токен не принят: возможно, он отозван — возьмите новый (Bot → Reset Token)",
        4005 => "уже идёт идентификация",
        4007 => "неверная последовательность RESUME",
        4008 => "слишком много пустых кадров подряд — снижаю темп",
        4009 => "сессия истекла, начинаю заново",
        4010 => "неверный шард",
        4011 => "нужен шардинг",
        4012 => "неизвестная версия API",
        4013 => "неверный набор интентов",
        4014 => "выключен привилегированный интент: включите Message Content Intent в Developer Portal → Bot",
        _ => return None,
    })
}

/// Запускает цикл подключений. Не возвращается, пока канал событий открыт.
pub async fn run(token: String, tx: Sender<Event>) {
    let mut backoff = 2u64;
    let mut intents = INTENTS;

    loop {
        match session(&token, &tx, intents).await {
            Ok(()) => backoff = 2,
            Err(error) => {
                // 4014 — почти всегда Message Content Intent, который не
                // включён в портале. Без него клиент работает: серверы, каналы,
                // история и отправка живут на REST, а у живых сообщений
                // остаётся пустой текст. Поэтому не сдаёмся, а входим без него.
                let closed = error.downcast_ref::<Closed>().map(|closed| closed.code);
                if closed == Some(4014) && intents & MESSAGE_CONTENT != 0 {
                    intents &= !MESSAGE_CONTENT;
                    let _ = tx
                        .send(Event::Note(
                            "Message Content Intent выключен: серверы и история работают, у живых сообщений текст будет пустым. Включить: Developer Portal → Bot → Message Content Intent"
                                .into(),
                        ))
                        .await;
                    continue;
                }

                let _ = tx
                    .send(Event::Gateway {
                        alive: false,
                        detail: Some(format!("{error}")),
                    })
                    .await;
                let _ = tx
                    .send(Event::Status(format!("соединение потеряно: {error}")))
                    .await;
                time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
            }
        }

        if tx.is_closed() {
            return;
        }
        let _ = tx.send(Event::Status("переподключаюсь…".into())).await;
    }
}

async fn session(token: &str, tx: &Sender<Event>, intents: u64) -> Result<()> {
    let (socket, _) = connect_async(URL)
        .await
        .context("не удалось открыть соединение с gateway")?;
    let (mut sink, mut stream) = socket.split();

    let hello = next_json(&mut stream, 20).await?;
    if hello["op"].as_u64() != Some(10) {
        bail!("первым кадром пришёл не HELLO");
    }
    let interval = hello["d"]["heartbeat_interval"]
        .as_u64()
        .unwrap_or(41_250)
        .max(1_000);

    send_json(
        &mut sink,
        json!({
            "op": 2,
            "d": {
                "token": token,
                "intents": intents,
                "properties": {
                    "os": std::env::consts::OS,
                    "browser": "FeatherDiscord",
                    "device": "FeatherDiscord",
                },
            }
        }),
    )
    .await?;

    let mut ticker = time::interval(Duration::from_millis(interval));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await; // первый тик срабатывает сразу

    let mut sequence: Option<i64> = None;

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                send_json(&mut sink, json!({"op": 1, "d": sequence})).await?;
            }
            incoming = stream.next() => {
                let message = match incoming {
                    Some(Ok(message)) => message,
                    Some(Err(error)) => bail!("websocket: {error}"),
                    None => bail!("gateway закрыл соединение"),
                };

                let text = match message {
                    WsMessage::Text(text) => text,
                    // Раньше закрытие просто проглатывалось и выглядело как
                    // «gateway закрыл соединение» без причины. Теперь видно код.
                    WsMessage::Close(frame) => {
                        let (code, reason) = frame
                            .map(|frame| (u16::from(frame.code), frame.reason.to_string()))
                            .unwrap_or((1005, String::new()));
                        return Err(Closed { code, reason }.into());
                    }
                    _ => continue,
                };
                let frame: Value = serde_json::from_str(text.as_str()).context("кадр не JSON")?;

                if let Some(seq) = frame["s"].as_i64() {
                    sequence = Some(seq);
                }

                match frame["op"].as_u64() {
                    // HELLO повторно — игнорируем.
                    Some(10) | Some(11) => {}
                    // Сервер просит переподключиться.
                    Some(7) => bail!("сервер попросил переподключиться"),
                    // Сессия сброшена: восстановить её нечем, начинаем заново.
                    Some(9) => bail!("сессия недействительна"),
                    Some(0) => dispatch(&frame, tx).await,
                    _ => {}
                }
            }
        }
    }
}

async fn dispatch(frame: &Value, tx: &Sender<Event>) {
    let name = frame["t"].as_str().unwrap_or_default();
    let data = &frame["d"];

    match name {
        "READY" => {
            let user = data["user"]["username"].as_str().unwrap_or("бот");
            let _ = tx
                .send(Event::Gateway {
                    alive: true,
                    detail: None,
                })
                .await;
            let _ = tx.send(Event::Ready { name: user.into() }).await;
        }
        "GUILD_CREATE" => {
            let Ok(raw) = serde_json::from_value::<RawGuild>(data.clone()) else {
                return;
            };
            let channels: Vec<crate::types::RawChannel> = data["channels"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| serde_json::from_value(item.clone()).ok())
                        .collect()
                })
                .unwrap_or_default();

            if let Some(guild) = guild_from_raw(&raw, &channels) {
                let _ = tx.send(Event::Guild(guild)).await;
            }
        }
        "MESSAGE_CREATE" => {
            let Ok(raw) = serde_json::from_value::<RawMessage>(data.clone()) else {
                return;
            };
            if let Some(message) = raw.to_model() {
                let _ = tx.send(Event::Message(message)).await;
            }
        }
        _ => {}
    }
}

async fn send_json(
    sink: &mut SplitSink<Socket, WsMessage>,
    value: Value,
) -> Result<()> {
    sink.send(WsMessage::text(value.to_string()))
        .await
        .context("не удалось отправить кадр в gateway")
}

async fn next_json(stream: &mut SplitStream<Socket>, seconds: u64) -> Result<Value> {
    loop {
        let message = timeout(Duration::from_secs(seconds), stream.next())
            .await
            .with_context(|| format!("gateway молчит {seconds} с"))?
            .context("соединение закрыто")?
            .context("ошибка websocket")?;

        if let WsMessage::Text(text) = message {
            return serde_json::from_str(text.as_str()).context("кадр не JSON");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Коды закрытия должны объяснять человеку, что делать, а не пугать числом.
    #[test]
    fn close_codes_are_explained() {
        let intents = Closed {
            code: 4014,
            reason: String::new(),
        }
        .to_string();
        assert!(intents.contains("Message Content"), "{intents}");

        let token = Closed {
            code: 4004,
            reason: String::new(),
        }
        .to_string();
        assert!(token.contains("токен"), "{token}");

        let unknown = Closed {
            code: 4321,
            reason: "просто так".into(),
        }
        .to_string();
        assert!(unknown.contains("4321"), "{unknown}");
    }

    /// Без Message Content Intent клиент обязан работать: падает только текст.
    #[test]
    fn message_content_is_a_single_bit() {
        assert_eq!(INTENTS & MESSAGE_CONTENT, MESSAGE_CONTENT);
        assert_ne!(INTENTS & !MESSAGE_CONTENT, 0);
    }
}
