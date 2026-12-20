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
pub const INTENTS: u64 = (1 << 0) | (1 << 7) | (1 << 9) | (1 << 12) | (1 << 15);

/// Запускает цикл подключений. Не возвращается, пока канал событий открыт.
pub async fn run(token: String, tx: Sender<Event>) {
    let mut backoff = 2u64;

    loop {
        match session(&token, &tx).await {
            Ok(()) => backoff = 2,
            Err(error) => {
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

async fn session(token: &str, tx: &Sender<Event>) -> Result<()> {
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
                "intents": INTENTS,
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

                let WsMessage::Text(text) = message else { continue };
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
