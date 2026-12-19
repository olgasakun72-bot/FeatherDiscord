//! Фаза 1: основной gateway, чтобы получить голосовые креды.
//!
//! Нужны четыре вещи: наш user_id (из READY), VOICE_STATE_UPDATE (даёт voice
//! session_id), VOICE_SERVER_UPDATE (даёт endpoint и token) и heartbeat, чтобы
//! сессию не выкинуло.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::time::{self, MissedTickBehavior};

use crate::ws;

#[derive(Debug, Clone)]
pub struct VoiceCredentials {
    /// Хост голосового сервера без порта (`c-ams13-….discord.media`).
    pub endpoint: String,
    pub token: String,
    /// Voice session id из VOICE_STATE_UPDATE — не путать с gateway-сессией.
    pub session_id: String,
    pub self_id: String,
}

pub async fn join(token: &str, guild_id: u64, channel_id: u64) -> Result<VoiceCredentials> {
    const URL: &str = "wss://gateway.discord.gg/?v=10&encoding=json";
    let (mut sink, mut stream) = ws::connect(URL).await?;

    let hello = ws::next_json(&mut stream, 10).await?;
    if hello["op"].as_u64() != Some(10) {
        bail!("gateway: первым кадром пришёл не HELLO: {hello}");
    }
    let interval = hello["d"]["heartbeat_interval"]
        .as_u64()
        .unwrap_or(41_250)
        .max(1_000);

    ws::send_json(
        &mut sink,
        json!({
            "op": 2,
            "d": {
                "token": token,
                "intents": 1 << 7, // GUILD_VOICE_STATES — иначе не будет VOICE_STATE_UPDATE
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
    ticker.tick().await; // первый тик interval() срабатывает сразу

    let mut sequence: Option<i64> = None;
    let mut self_id: Option<String> = None;
    let mut session_id: Option<String> = None;
    let mut voice: Option<(String, String)> = None;
    let deadline = time::Instant::now() + Duration::from_secs(30);

    loop {
        tokio::select! {
            _ = time::sleep_until(deadline) => {
                bail!(
                    "gateway: за 30 с не пришли креды (self_id={:?}, voice_state={:?}, voice_server={})",
                    self_id,
                    session_id,
                    voice.is_some()
                );
            }
            _ = ticker.tick() => {
                ws::send_json(&mut sink, json!({ "op": 1, "d": sequence })).await?;
            }
            message = stream.next() => {
                let message = message.context("gateway: соединение закрыто")??;
                let Some(text) = ws::text_of(message) else { continue };
                let frame: Value = serde_json::from_str(&text).context("gateway: битый кадр")?;

                if let Some(value) = frame["s"].as_i64() {
                    sequence = Some(value);
                }

                match frame["t"].as_str().unwrap_or_default() {
                    "READY" => {
                        self_id = frame["d"]["user"]["id"].as_str().map(str::to_string);
                        ws::send_json(&mut sink, json!({
                            "op": 4,
                            "d": {
                                "guild_id": guild_id.to_string(),
                                "channel_id": channel_id.to_string(),
                                // Глушим себя: щуп не должен ничего транслировать в канал.
                                "self_mute": true,
                                "self_deaf": true,
                            }
                        })).await?;
                    }
                    "VOICE_STATE_UPDATE" => {
                        let data = &frame["d"];
                        let is_me = data["user_id"].as_str().is_some()
                            && data["user_id"].as_str() == self_id.as_deref();
                        if is_me {
                            if let Some(id) = data["session_id"].as_str() {
                                session_id = Some(id.to_string());
                            }
                        }
                    }
                    "VOICE_SERVER_UPDATE" => {
                        let data = &frame["d"];
                        if let (Some(endpoint), Some(token)) =
                            (data["endpoint"].as_str(), data["token"].as_str())
                        {
                            voice = Some((endpoint.to_string(), token.to_string()));
                        }
                    }
                    _ => {}
                }

                if let (Some(session_id), Some((endpoint, token)), Some(self_id)) =
                    (session_id.clone(), voice.clone(), self_id.clone())
                {
                    let host = endpoint
                        .rsplit_once(':')
                        .map(|(host, _port)| host.to_string())
                        .unwrap_or(endpoint);
                    return Ok(VoiceCredentials { endpoint: host, token, session_id, self_id });
                }
            }
        }
    }
}
