//! Маленькая обёртка над WebSocket: то, что нужно щупу, и ничего больше.
//!
//! Сокет сразу разделяется на sink/stream: иначе `select!` не даст писать в
//! сокет из одной ветки и читать из другой.

use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
pub type Sink = SplitSink<Ws, Message>;
pub type Stream = SplitStream<Ws>;

pub async fn connect(url: &str) -> Result<(Sink, Stream)> {
    let (socket, _) = connect_async(url)
        .await
        .with_context(|| format!("не удалось подключиться к {url}"))?;
    Ok(socket.split())
}

pub async fn send_json(sink: &mut Sink, value: Value) -> Result<()> {
    sink.send(Message::text(value.to_string()))
        .await
        .context("не удалось отправить кадр")
}

pub fn text_of(message: Message) -> Option<String> {
    match message {
        Message::Text(text) => Some(text.as_str().to_string()),
        _ => None,
    }
}

/// Ждёт следующий текстовый кадр и разбирает его как JSON.
pub async fn next_json(stream: &mut Stream, seconds: u64) -> Result<Value> {
    loop {
        let message = timeout(Duration::from_secs(seconds), stream.next())
            .await
            .with_context(|| format!("нет ответа {seconds} с"))?
            .context("соединение закрыто")?
            .context("ошибка websocket")?;

        if let Some(text) = text_of(message) {
            return serde_json::from_str(&text).context("кадр не разбирается как JSON");
        }
    }
}
