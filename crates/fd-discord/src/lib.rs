//! Сеть Discord: REST + Gateway, без UI и без GPUI.
//!
//! Устройство: приложение вызывает [`Backend::start`], получает поток событий
//! и канал команд. Всё сетевое живёт в отдельном потоке с собственным
//! tokio-рантаймом, поэтому UI никогда не ждёт сеть: он раз в 50 мс забирает
//! накопившиеся события. Если токена нет — `None`, и приложение работает
//! на демо-данных.
//!
//! Токен — **бота**, не пользователя: self-bot нарушает правила Discord и
//! приводит к блокировке аккаунта. Как завести бота — `docs/ACCOUNT.md`.

pub mod auth;
pub mod gateway;
pub mod rest;
pub mod types;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender as StdSender, channel};

use anyhow::{Context, Result};
use fd_model::{Guild, Id, Message, User};
use tokio::sync::mpsc::Sender;

pub use types::{guild_from_raw, parse_timestamp};

use crate::rest::Rest;

/// Что сеть говорит интерфейсу.
#[derive(Debug, Clone)]
pub enum Event {
    /// Строка состояния для заголовка канала.
    Status(String),
    /// Кто мы — чтобы подписывать собственные сообщения.
    Me(User),
    Ready { name: String },
    /// Сервер целиком: и при загрузке, и живым GUILD_CREATE.
    Guild(Guild),
    /// Живое сообщение (в том числе наше собственное).
    Message(Message),
    /// Догруженная история канала.
    History { channel_id: Id, messages: Vec<Message> },
    Sent(Message),
    SendFailed { channel_id: Id, content: String },
    /// Живое соединение: живо ли и, если нет, почему.
    Gateway { alive: bool, detail: Option<String> },
    /// Снимок серверов по REST: сколько бот видит и не сломалось ли что-то.
    Snapshot { total: usize, error: Option<String> },
    /// Предупреждение, которое надо показать, но которое не ошибка.
    /// Пример: клиент вошёл без Message Content Intent.
    Note(String),
}

/// Что интерфейс просит у сети.
#[derive(Debug, Clone)]
pub enum Command {
    History { channel_id: Id, limit: u16 },
    Send { channel_id: Id, content: String },
}

pub struct Backend {
    pub events: Receiver<Event>,
    commands: StdSender<Command>,
    /// Откуда взялся токен — показываем в статусе, чтобы не гадать.
    pub account: String,
}

impl Backend {
    /// Запускает сеть, если найден токен. Отсутствие токена — не ошибка:
    /// приложение просто покажет демо-данные.
    pub fn start() -> Option<Self> {
        let (token, account) = load_token()?;

        let (event_tx, event_rx) = channel();
        let (command_tx, command_rx) = channel();

        std::thread::Builder::new()
            .name("fd-net".into())
            .spawn(move || {
                if let Err(error) = run(token, event_tx.clone(), command_rx) {
                    let _ = event_tx.send(Event::Status(format!("сеть: {error:#}")));
                }
            })
            .map_err(|error| eprintln!("не удалось запустить сетевой поток: {error}"))
            .ok()?;

        Some(Self {
            events: event_rx,
            commands: command_tx,
            account,
        })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

/// Токен: сначала переменная окружения, потом файл конфигурации.
/// Файл удобнее для запуска по двойному клику, где окружение пустое.
pub fn load_token() -> Option<(String, String)> {
    if let Ok(value) = std::env::var("FD_TOKEN") {
        let token = value.trim().to_string();
        if !token.is_empty() {
            return Some((token, "переменная FD_TOKEN".into()));
        }
    }

    let path = token_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let token = text.lines().next()?.trim().to_string();
    if token.is_empty() {
        return None;
    }
    Some((token, format!("файл {}", path.display())))
}

pub fn token_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|appdata| appdata.join("FeatherDiscord"))
        })
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;

    // На Windows APPDATA уже конечная папка, на Unix нужен подкаталог.
    if std::env::var_os("APPDATA").is_some() && std::env::var_os("XDG_CONFIG_HOME").is_none() {
        return Some(base.join("token"));
    }
    Some(base.join("featherdiscord").join("token"))
}

fn run(token: String, events: StdSender<Event>, commands: Receiver<Command>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("fd-net-worker")
        .enable_all()
        .build()
        .context("не удалось создать tokio-рантайм")?;

    runtime.block_on(async move {
        if let Err(error) = setup(token, events, commands).await {
            eprintln!("сеть: {error:#}");
        }
    });

    Ok(())
}

async fn setup(
    token: String,
    events: StdSender<Event>,
    commands: Receiver<Command>,
) -> Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Event>(2048);

    // Мост: tokio-канал → обычный канал, который читает UI-поток.
    let forward = events.clone();
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if forward.send(event).is_err() {
                return;
            }
        }
    });

    let rest = Rest::new(token.clone())?;

    let snapshot_rest = rest.clone();
    let snapshot_tx = tx.clone();
    tokio::spawn(async move {
        if let Err(error) = load_snapshot(snapshot_rest, snapshot_tx.clone()).await {
            let _ = snapshot_tx
                .send(Event::Status(format!("загрузка серверов: {error:#}")))
                .await;
        }
    });

    let gateway_tx = tx.clone();
    tokio::spawn(gateway::run(token, gateway_tx));

    // Команды из UI: `recv` блокирующий, поэтому уводим его в blocking-пул.
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        while let Ok(command) = commands.recv() {
            let rest = rest.clone();
            let tx = tx.clone();
            handle.spawn(async move { handle_command(rest, command, tx).await });
        }
    });

    // Рантайм должен жить, пока живо приложение.
    std::future::pending::<()>().await;
    Ok(())
}

async fn load_snapshot(rest: Rest, tx: Sender<Event>) -> Result<()> {
    let _ = tx
        .send(Event::Status("подключаюсь к Discord…".into()))
        .await;

    if let Some(user) = rest.me().await.ok().and_then(|raw| raw.to_model()) {
        let _ = tx.send(Event::Me(user)).await;
    }

    let guilds = match rest.guilds().await {
        Ok(guilds) => guilds,
        Err(error) => {
            // Без этого сообщения UI не отличает «бот никуда не приглашён» от
            // «REST не ответил» и советует не то.
            let _ = tx
                .send(Event::Snapshot {
                    total: 0,
                    error: Some(format!("{error:#}")),
                })
                .await;
            return Err(error);
        }
    };

    let total = guilds.len();

    for raw in guilds {
        let Ok(id) = raw.id.parse::<Id>() else {
            continue;
        };
        let channels = rest.channels(id).await.unwrap_or_default();
        if let Some(guild) = guild_from_raw(&raw, &channels) {
            let _ = tx.send(Event::Guild(guild)).await;
        }
    }

    let _ = tx.send(Event::Snapshot { total, error: None }).await;
    let _ = tx
        .send(Event::Status(format!(
            "Discord подключён · серверов: {total}"
        )))
        .await;

    Ok(())
}

async fn handle_command(rest: Rest, command: Command, tx: Sender<Event>) {
    match command {
        Command::History { channel_id, limit } => match rest.messages(channel_id, limit).await {
            Ok(raw) => {
                let messages: Vec<Message> = raw.iter().filter_map(|item| item.to_model()).collect();
                let _ = tx.send(Event::History { channel_id, messages }).await;
            }
            Err(error) => {
                let _ = tx
                    .send(Event::Status(format!("история не загрузилась: {error:#}")))
                    .await;
            }
        },
        Command::Send { channel_id, content } => match rest.send(channel_id, &content).await {
            Ok(raw) => {
                if let Some(message) = raw.to_model() {
                    let _ = tx.send(Event::Sent(message)).await;
                }
            }
            Err(error) => {
                let _ = tx
                    .send(Event::SendFailed {
                        channel_id,
                        content,
                    })
                    .await;
                let _ = tx
                    .send(Event::Status(format!("не отправлено: {error:#}")))
                    .await;
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_path_is_under_config_dir() {
        // Путь не должен указывать прямо в домашний каталог: токен — не файл
        // в корне дома, а конфигурация.
        let path = token_path().expect("путь к токену");
        assert!(path.ends_with("token"), "{path:?}");
        assert!(path.components().count() >= 3, "{path:?}");
    }
}
