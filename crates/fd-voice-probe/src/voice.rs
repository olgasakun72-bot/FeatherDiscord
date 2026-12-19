//! Фаза 2: голосовой WebSocket и UDP.
//!
//! Порядок ровно такой, как его делает живой клиент:
//! HELLO(8) → IDENTIFY(0) → READY(2) → IP discovery по UDP →
//! SELECT_PROTOCOL(1) → SESSION_DESCRIPTION(4) → heartbeat(3) и приём RTP.
//!
//! Щуп намеренно **не** отправляет звук: он проверяет путь и выясняет, что
//! потребует сервер (режим шифрования, DAVE), а не притворяется говорящим.

use std::time::{Duration, Instant as StdInstant};

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::net::UdpSocket;
use tokio::time::{self, MissedTickBehavior};

use crate::discovery;
use crate::gateway::VoiceCredentials;
use crate::ws;

/// Единственный режим, который поддерживают все живые клиенты.
pub const MODE: &str = "aead_xchacha20_poly1305_rtpsize";

#[derive(Debug, Clone)]
pub struct VoiceReady {
    pub ssrc: u32,
    pub ip: String,
    pub port: u16,
    pub modes: Vec<String>,
    pub experiments: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SessionDescription {
    pub mode: String,
    pub secret_key_len: usize,
    pub dave_protocol_version: u16,
}

pub struct Options {
    pub guild_id: u64,
    pub listen: Duration,
    pub advertise_dave: bool,
}

pub struct Report {
    pub url: String,
    pub ready: VoiceReady,
    pub session: SessionDescription,
    pub external: discovery::External,
    pub udp_rtt: Option<Duration>,
    pub packets: u64,
    pub bytes: u64,
    pub listen: Duration,
}

pub fn parse_ready(data: &Value) -> Result<VoiceReady> {
    Ok(VoiceReady {
        ssrc: data["ssrc"]
            .as_u64()
            .context("voice: в READY нет ssrc")? as u32,
        ip: data["ip"]
            .as_str()
            .context("voice: в READY нет ip")?
            .to_string(),
        port: data["port"].as_u64().context("voice: в READY нет port")? as u16,
        modes: string_array(data, "modes"),
        experiments: string_array(data, "experiments"),
    })
}

pub fn parse_session_description(data: &Value) -> Result<SessionDescription> {
    let secret_key_len = data["secret_key"]
        .as_array()
        .map(|key| key.len())
        .unwrap_or(0);
    if secret_key_len == 0 {
        bail!("voice: в SESSION_DESCRIPTION нет secret_key");
    }

    Ok(SessionDescription {
        mode: data["mode"].as_str().unwrap_or_default().to_string(),
        secret_key_len,
        dave_protocol_version: data["dave_protocol_version"].as_u64().unwrap_or(0) as u16,
    })
}

fn string_array(data: &Value, key: &str) -> Vec<String> {
    data[key]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub async fn run(credentials: &VoiceCredentials, options: &Options) -> Result<Report> {
    let url = format!("wss://{}/?v=4", credentials.endpoint);
    let (mut sink, mut stream) = ws::connect(&url).await?;

    let hello = ws::next_json(&mut stream, 10).await?;
    if hello["op"].as_u64() != Some(8) {
        bail!("voice: первым кадром пришёл не HELLO: {hello}");
    }
    let interval = hello["d"]["heartbeat_interval"]
        .as_u64()
        .unwrap_or(13_500)
        .max(1_000);

    let mut identify = json!({
        "op": 0,
        "d": {
            "server_id": options.guild_id.to_string(),
            "user_id": credentials.self_id.as_str(),
            "session_id": credentials.session_id.as_str(),
            "token": credentials.token.as_str(),
            "video": false,
        }
    });
    if options.advertise_dave {
        // Честно объявляем DAVE только по флагу: без MLS-стека мы его не потянем,
        // а сервер после такого объявления начнёт присылать пакеты для DAVE.
        identify["d"]["max_dave_protocol_version"] = json!(1);
    }
    ws::send_json(&mut sink, identify).await?;

    let mut ticker = time::interval(Duration::from_millis(interval));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker.tick().await; // первый тик interval() срабатывает сразу
    let mut heartbeats: u64 = 0;

    let ready = loop {
        let frame = next_frame(&mut sink, &mut stream, &mut ticker, &mut heartbeats, 15).await?;
        match frame["op"].as_u64() {
            Some(2) => break parse_ready(&frame["d"])?,
            Some(13) => bail!("voice: сервер закрыл соединение: {}", frame["d"]),
            _ => {}
        }
    };

    let socket = UdpSocket::bind("0.0.0.0:0")
        .await
        .context("не удалось открыть UDP-сокет")?;
    socket
        .connect((ready.ip.as_str(), ready.port))
        .await
        .with_context(|| format!("не удалось отправить UDP на {}:{}", ready.ip, ready.port))?;

    let mut buffer = [0u8; 1500];
    let mut external = None;
    let mut udp_rtt = None;

    for _ in 0..3 {
        let started = StdInstant::now();
        socket
            .send(&discovery::request(ready.ssrc))
            .await
            .context("не удалось отправить IP discovery")?;

        match time::timeout(Duration::from_secs(2), socket.recv(&mut buffer)).await {
            Ok(Ok(length)) => {
                if let Some(parsed) = discovery::parse_response(&buffer[..length]) {
                    udp_rtt = Some(started.elapsed());
                    external = Some(parsed);
                    break;
                }
            }
            _ => continue,
        }
    }

    let external =
        external.context("IP discovery: voice-сервер не ответил по UDP (порт зарезан?)")?;

    ws::send_json(
        &mut sink,
        json!({
            "op": 1,
            "d": {
                "protocol": "udp",
                "data": {
                    "address": external.address.as_str(),
                    "port": external.port,
                    "mode": MODE,
                }
            }
        }),
    )
    .await?;

    let session = loop {
        let frame = next_frame(&mut sink, &mut stream, &mut ticker, &mut heartbeats, 10).await?;
        match frame["op"].as_u64() {
            Some(4) => break parse_session_description(&frame["d"])?,
            Some(13) => bail!("voice: сервер отклонил SELECT_PROTOCOL: {}", frame["d"]),
            _ => {}
        }
    };

    let deadline = time::Instant::now() + options.listen;
    let mut packets: u64 = 0;
    let mut bytes: u64 = 0;

    loop {
        tokio::select! {
            _ = time::sleep_until(deadline) => break,
            _ = ticker.tick() => {
                heartbeats += 1;
                ws::send_json(&mut sink, json!({ "op": 3, "d": heartbeats })).await?;
            }
            message = stream.next() => {
                let message = message.context("voice: соединение закрыто")??;
                let Some(text) = ws::text_of(message) else { continue };
                let frame: Value = serde_json::from_str(&text).context("voice: битый кадр")?;
                if frame["op"].as_u64() == Some(13) {
                    break;
                }
            }
            received = socket.recv(&mut buffer) => {
                if let Ok(length) = received {
                    packets += 1;
                    bytes += length as u64;
                }
            }
        }
    }

    Ok(Report {
        url,
        ready,
        session,
        external,
        udp_rtt,
        packets,
        bytes,
        listen: options.listen,
    })
}

async fn next_frame(
    sink: &mut ws::Sink,
    stream: &mut ws::Stream,
    ticker: &mut time::Interval,
    heartbeats: &mut u64,
    timeout_secs: u64,
) -> Result<Value> {
    let deadline = time::Instant::now() + Duration::from_secs(timeout_secs);

    loop {
        tokio::select! {
            _ = time::sleep_until(deadline) => {
                bail!("voice: за {timeout_secs} с не пришёл ожидаемый кадр");
            }
            _ = ticker.tick() => {
                *heartbeats += 1;
                ws::send_json(sink, json!({ "op": 3, "d": *heartbeats })).await?;
            }
            message = stream.next() => {
                let message = message.context("voice: соединение закрыто")??;
                let Some(text) = ws::text_of(message) else { continue };
                return serde_json::from_str(&text).context("voice: битый кадр");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ready() {
        let data: Value = serde_json::from_str(
            r#"{
                "ssrc": 1234,
                "ip": "203.0.113.9",
                "port": 50001,
                "modes": ["aead_xchacha20_poly1305_rtpsize", "aead_aes256_gcm_rtpsize"],
                "experiments": ["fixed_key_encryption"]
            }"#,
        )
        .expect("json");

        let ready = parse_ready(&data).expect("ready");
        assert_eq!(ready.ssrc, 1234);
        assert_eq!(ready.port, 50001);
        assert!(ready.modes.iter().any(|mode| mode == MODE));
    }

    #[test]
    fn parses_session_description() {
        let data: Value = serde_json::from_str(
            r#"{
                "mode": "aead_xchacha20_poly1305_rtpsize",
                "secret_key": [1, 2, 3, 4],
                "dave_protocol_version": 1
            }"#,
        )
        .expect("json");

        let session = parse_session_description(&data).expect("session");
        assert_eq!(session.mode, MODE);
        assert_eq!(session.secret_key_len, 4);
        assert_eq!(session.dave_protocol_version, 1);
    }

    #[test]
    fn session_without_key_is_an_error() {
        let data: Value = serde_json::from_str(r#"{"mode":"aead_xchacha20_poly1305_rtpsize"}"#)
            .expect("json");
        assert!(parse_session_description(&data).is_err());
    }
}
