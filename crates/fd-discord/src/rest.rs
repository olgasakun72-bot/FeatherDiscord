//! REST API Discord v10.
//!
//! Только то, что нужно клиенту на старте: кто я, мои серверы, каналы,
//! последние сообщения и отправка. Всё медленное (сеть) живёт в фоновом
//! потоке, поэтому блокирующих вызовов в UI нет.

use anyhow::{bail, Context, Result};
use fd_model::Id;
use serde::de::DeserializeOwned;

use crate::types::{RawChannel, RawGuild, RawMessage, RawUser};

const BASE: &str = "https://discord.com/api/v10";
const USER_AGENT: &str = "FeatherDiscord (https://github.com/olgasakun72-bot/FeatherDiscord, 0.1)";

#[derive(Clone)]
pub struct Rest {
    client: reqwest::Client,
    token: String,
    /// `Bot`-префикс есть только у токена бота: токен пользователя идёт как есть.
    bot: bool,
}

impl Rest {
    pub fn new(token: impl Into<String>) -> Result<Self> {
        Self::build(token, true)
    }

    /// Клиент с токеном пользователя. Нужен ровно в одном месте — чтобы
    /// отличить «это токен аккаунта» от «токен битый» и сказать это человеку.
    pub fn as_user(token: impl Into<String>) -> Result<Self> {
        Self::build(token, false)
    }

    fn build(token: impl Into<String>, bot: bool) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .build()
            .context("не удалось создать HTTP-клиент")?;
        Ok(Self {
            client,
            token: token.into(),
            bot,
        })
    }

    fn authorization(&self) -> String {
        if self.bot {
            format!("Bot {}", self.token)
        } else {
            self.token.clone()
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let response = self
            .client
            .get(format!("{BASE}{path}"))
            .header("Authorization", self.authorization())
            .send()
            .await
            .with_context(|| format!("GET {path}: сеть недоступна"))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            bail!("GET {path}: {status} — {}", shorten(&body));
        }

        response
            .json::<T>()
            .await
            .with_context(|| format!("GET {path}: неожиданный ответ"))
    }

    /// Кто мы: нужно, чтобы подписывать свои сообщения.
    pub async fn me(&self) -> Result<RawUser> {
        self.get("/users/@me").await
    }

    /// Список серверов. Разбираем по одному элементу: если Discord прислал
    /// сервер без имени (бывает у недоступных), терять весь список глупо.
    pub async fn guilds(&self) -> Result<Vec<RawGuild>> {
        let items: Vec<serde_json::Value> = self.get("/users/@me/guilds").await?;
        Ok(items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect())
    }

    pub async fn channels(&self, guild_id: Id) -> Result<Vec<RawChannel>> {
        let items: Vec<serde_json::Value> =
            self.get(&format!("/guilds/{guild_id}/channels")).await?;
        Ok(items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect())
    }

    /// Последние сообщения канала, от старых к новым — в том порядке,
    /// в котором их рисует лента.
    pub async fn messages(&self, channel_id: Id, limit: u16) -> Result<Vec<RawMessage>> {
        let items: Vec<serde_json::Value> = self
            .get(&format!("/channels/{channel_id}/messages?limit={limit}"))
            .await?;
        let mut messages: Vec<RawMessage> = items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect();
        messages.reverse();
        Ok(messages)
    }

    pub async fn send(&self, channel_id: Id, content: &str) -> Result<RawMessage> {
        let response = self
            .client
            .post(format!("{BASE}/channels/{channel_id}/messages"))
            .header("Authorization", self.authorization())
            .json(&SendBody { content })
            .send()
            .await
            .context("POST /messages: сеть недоступна")?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            bail!("отправка не удалась: {status} — {}", shorten(&body));
        }

        response
            .json::<RawMessage>()
            .await
            .context("отправка: неожиданный ответ")
    }
}

#[derive(serde::Serialize)]
struct SendBody<'a> {
    content: &'a str,
}

/// Discord любит длинные JSON-ошибки; в статус-строке нужен смысл, а не полотно.
fn shorten(text: &str) -> String {
    let limit = 160;
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let shortened: String = text.chars().take(limit).collect();
    format!("{shortened}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_errors_are_kept_as_is() {
        assert_eq!(shorten("401: Unauthorized"), "401: Unauthorized");
    }

    #[test]
    fn long_errors_are_cut() {
        let cut = shorten(&"x".repeat(500));
        assert_eq!(cut.chars().count(), 161);
    }
}
