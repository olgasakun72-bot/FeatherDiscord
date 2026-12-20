//! Корневое представление: рейл серверов, сайдбар каналов, лента, композер.
//!
//! Два режима в одном типе:
//! - **сеть** — есть токен бота (`FD_TOKEN` или файл), данные приходят из Discord
//!   через `fd_discord::Backend`, лента обновляется живыми событиями;
//! - **демо** — токена нет, показываем синтетику, чтобы окно не было пустым.
//!
//! Сеть никогда не выполняется в кадре отрисовки: фоновый поток складывает
//! события в канал, а UI раз в 50 мс забирает накопившееся. Поэтому скролл и
//! ввод не зависят от ответа Discord.

use std::rc::Rc;
use std::time::Duration;

use fd_discord::{Backend, Command, Event};
use fd_model::{Channel, ChannelKind, Delivery, Guild, Id, Message, User, demo};
use fd_ui::{theme, widgets};
use gpui::{
    AnyElement, ClickEvent, FocusHandle, KeyDownEvent, ListAlignment, ListState, Window, div, list,
    prelude::*, px, rgb,
};

/// Сколько сообщений просим у REST за один раз.
const HISTORY_LIMIT: u16 = 50;

/// Как часто проверяем, не пришло ли что-то из сети.
const PUMP_INTERVAL: Duration = Duration::from_millis(50);

pub struct Root {
    guilds: Vec<Guild>,
    guild_ix: usize,
    channel_ix: usize,
    /// `Rc`, чтобы кадр не копировал ленту: список забирает её по ссылке.
    messages: Rc<Vec<Message>>,
    list_state: ListState,
    composer: String,
    composer_focus: FocusHandle,
    me: User,
    status: String,
    network: Option<Backend>,
}

impl Root {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let network = Backend::start();

        let (guilds, status) = match network.as_ref() {
            Some(backend) => (
                Vec::new(),
                format!("подключаюсь к Discord… (токен: {})", backend.account),
            ),
            None => (
                demo::guilds(),
                "демо-режим: токена нет — см. docs/ACCOUNT.md".to_string(),
            ),
        };

        let mut root = Self {
            guilds,
            guild_ix: 0,
            channel_ix: 0,
            list_state: ListState::new(0, ListAlignment::Bottom, px(600.)),
            messages: Rc::new(Vec::new()),
            composer: String::new(),
            composer_focus: cx.focus_handle(),
            me: demo::me(),
            status,
            network,
        };

        if root.network.is_none() {
            root.open_demo_channel();
        }
        root.spawn_pump(cx);
        root
    }

    /// Нужен `main`, чтобы поставить фокус в композер после открытия окна.
    pub fn focus_handle(&self) -> FocusHandle {
        self.composer_focus.clone()
    }

    /// Раз в 50 мс забирает события сети и перерисовывает окно, если что-то было.
    fn spawn_pump(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PUMP_INTERVAL).await;
            let alive = this
                .update(cx, |root, cx| {
                    let events = root.take_events();
                    if events.is_empty() {
                        return false;
                    }
                    for event in events {
                        root.apply(event);
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
        })
        .detach();
    }

    fn take_events(&mut self) -> Vec<Event> {
        let mut batch = Vec::new();
        if let Some(network) = self.network.as_ref() {
            while batch.len() < 512 {
                match network.events.try_recv() {
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
        }
        batch
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Status(text) => self.status = text,
            Event::Ready { name } => self.status = format!("подключён как {name}"),
            Event::Me(user) => self.me = user,
            Event::Guild(guild) => self.upsert_guild(guild),
            Event::Message(message) => self.push_live(message),
            Event::History {
                channel_id,
                messages,
            } => {
                if self.current_channel_id() == Some(channel_id) {
                    self.messages = Rc::new(messages);
                    self.list_state.reset(self.messages.len());
                    self.list_state.scroll_to_end();
                }
            }
            Event::Sent(message) => self.confirm_sent(message),
            Event::SendFailed {
                channel_id,
                content,
            } => self.mark_failed(channel_id, &content),
        }
    }

    /// Первый сервер приходит асинхронно: как только он есть — открываем канал.
    fn upsert_guild(&mut self, guild: Guild) {
        let was_empty = self.guilds.is_empty();

        match self
            .guilds
            .iter()
            .position(|existing| existing.id == guild.id)
        {
            Some(index) => {
                let previous = &self.guilds[index];
                let mut merged = guild;
                merged.unread = previous.unread;
                for channel in merged.channels.iter_mut() {
                    if let Some(old) = previous.channels.iter().find(|c| c.id == channel.id) {
                        channel.unread = old.unread;
                        channel.mentions = old.mentions;
                    }
                }
                self.guilds[index] = merged;
            }
            None => self.guilds.push(guild),
        }

        if was_empty {
            self.guild_ix = 0;
            self.channel_ix = 0;
            self.open_channel();
        }
    }

    fn current_channel(&self) -> Option<Channel> {
        self.guilds
            .get(self.guild_ix)
            .and_then(|guild| guild.channels.get(self.channel_ix))
            .cloned()
    }

    fn current_channel_id(&self) -> Option<Id> {
        self.current_channel().map(|channel| channel.id)
    }

    fn select_guild(&mut self, index: usize) {
        if index == self.guild_ix || index >= self.guilds.len() {
            return;
        }
        self.guild_ix = index;
        self.channel_ix = 0;
        self.open_channel();
    }

    fn select_channel(&mut self, index: usize) {
        if index == self.channel_ix {
            return;
        }
        self.channel_ix = index;
        self.open_channel();
    }

    /// Открывает текущий канал: в сетевом режиме просит историю, в демо — генерирует.
    fn open_channel(&mut self) {
        let Some(channel_id) = self.current_channel_id() else {
            return;
        };

        if let Some(network) = self.network.as_ref() {
            network.send(Command::History {
                channel_id,
                limit: HISTORY_LIMIT,
            });
        }

        if self.network.is_some() {
            self.messages = Rc::new(Vec::new());
            self.list_state.reset(0);
            self.status = "загружаю историю…".to_string();
        } else {
            self.open_demo_channel();
        }
    }

    fn open_demo_channel(&mut self) {
        let channel_id = self.current_channel_id().unwrap_or_default();
        let count = 200 + (self.guild_ix * 37 + self.channel_ix * 11) % 300;
        self.messages = Rc::new(demo::messages(channel_id, count));
        self.list_state.reset(self.messages.len());
        self.list_state.scroll_to_end();
    }

    fn push_live(&mut self, message: Message) {
        if self.current_channel_id() == Some(message.channel_id) {
            if self.messages.iter().any(|existing| existing.id == message.id) {
                return;
            }
            Rc::make_mut(&mut self.messages).push(message);
            self.list_state.reset(self.messages.len());
            self.list_state.scroll_to_end();
            return;
        }

        // Сообщение в другом канале: копим непрочитанное, как Discord.
        for guild in self.guilds.iter_mut() {
            if let Some(channel) = guild
                .channels
                .iter_mut()
                .find(|channel| channel.id == message.channel_id)
            {
                channel.unread += 1;
                guild.unread += 1;
                break;
            }
        }
    }

    fn confirm_sent(&mut self, message: Message) {
        let messages = Rc::make_mut(&mut self.messages);

        if messages.iter().any(|existing| existing.id == message.id) {
            return;
        }

        match messages
            .iter()
            .rposition(|existing| existing.delivery == Delivery::Pending)
        {
            Some(index) => messages[index] = message,
            None => messages.push(message),
        }

        let count = messages.len();
        self.list_state.reset(count);
        self.list_state.scroll_to_end();
    }

    fn mark_failed(&mut self, channel_id: Id, content: &str) {
        let messages = Rc::make_mut(&mut self.messages);
        if let Some(index) = messages.iter().rposition(|existing| {
            existing.delivery == Delivery::Pending
                && existing.channel_id == channel_id
                && existing.content == content
        }) {
            messages[index].delivery = Delivery::Failed;
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(channel_id) = self.current_channel_id() else {
            return;
        };
        let sent_at = unix_ms();

        Rc::make_mut(&mut self.messages).push(Message {
            // Временный id: настоящий придёт из Discord (Event::Sent).
            id: sent_at as u64,
            channel_id,
            author: self.me.clone(),
            content: text.clone(),
            sent_at,
            edited: false,
            delivery: Delivery::Pending,
        });

        self.list_state.reset(self.messages.len());
        self.list_state.scroll_to_end();
        self.composer.clear();

        if let Some(network) = self.network.as_ref() {
            network.send(Command::Send {
                channel_id,
                content: text,
            });
        } else {
            let messages = Rc::make_mut(&mut self.messages);
            if let Some(last) = messages.last_mut() {
                last.delivery = Delivery::Sent;
            }
        }

        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "enter" => {
                self.send(cx);
                return;
            }
            "backspace" => {
                if modifiers.control {
                    self.composer.clear();
                } else {
                    self.composer.pop();
                }
                cx.notify();
                return;
            }
            "escape" => {
                self.composer.clear();
                cx.notify();
                return;
            }
            _ => {}
        }

        if modifiers.control || modifiers.alt {
            return;
        }

        // Пока простой ввод по символам: полноценный `EntityInputHandler`
        // (вставка, выделение, IME) — следующий шаг.
        if let Some(text) = event.keystroke.key_char.as_ref() {
            self.composer.push_str(text);
            cx.notify();
        }
    }

    fn render_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let guilds = self.guilds.clone();
        let selected = self.guild_ix;

        let mut rail = div()
            .w(px(theme::RAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_3()
            .bg(theme::rail());

        for (index, guild) in guilds.into_iter().enumerate() {
            let is_selected = index == selected;
            rail = rail.child(
                div()
                    .id(("guild", index))
                    .w_full()
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_guild(index);
                        cx.notify();
                    }))
                    .child(widgets::guild_icon(&guild, is_selected)),
            );
        }

        rail.into_any()
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let guild = self.guilds.get(self.guild_ix).cloned();
        let selected = self.channel_ix;

        let mut channels = div().flex().flex_col().gap_1().px_2();
        if let Some(guild) = guild.as_ref() {
            for (index, channel) in guild.channels.iter().cloned().enumerate() {
                let is_selected = index == selected;
                channels = channels.child(
                    div()
                        .id(("channel", index))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.select_channel(index);
                            cx.notify();
                        }))
                        .child(widgets::channel_row(&channel, is_selected)),
                );
            }
        }

        let title = guild
            .map(|guild| guild.name)
            .unwrap_or_else(|| "FeatherDiscord".to_string());

        div()
            .w(px(theme::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::sidebar())
            .child(
                div()
                    .h(px(theme::HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_3()
                    .border_b_1()
                    .border_color(theme::divider())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(title),
                    ),
            )
            .child(section_label("КАНАЛЫ"))
            .child(channels)
            .into_any()
    }

    fn render_chat(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let channel = self.current_channel();
        let title = channel
            .as_ref()
            .map(|channel| channel.name.clone())
            .unwrap_or_else(|| "—".to_string());
        let subtitle = self.status.clone();

        let messages = self.messages.clone();
        let list_state = self.list_state.clone();

        let feed: AnyElement = if messages.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(px(420.))
                        .text_sm()
                        .text_color(rgb(theme::MUTED))
                        .child(empty_hint(self.network.is_some(), channel.as_ref())),
                )
                .into_any()
        } else {
            list(list_state, move |index, _window, _cx| {
                let grouped = fd_model::is_grouped(&messages, index);
                widgets::message_row(&messages[index], grouped)
            })
            .flex_1()
            .into_any()
        };

        let header = div()
            .h(px(theme::HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .border_b_1()
            .border_color(theme::divider())
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(theme::TEXT))
                    .child(format!("# {title}")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(subtitle),
            );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::bg())
            .child(header)
            .child(feed)
            .child(self.render_composer(cx))
            .into_any()
    }

    fn render_composer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.composer_focus.clone();
        let text = self.composer.clone();
        let is_empty = text.is_empty();
        let color = if is_empty {
            rgb(theme::MUTED)
        } else {
            rgb(theme::TEXT)
        };

        div()
            .px_4()
            .pt_2()
            .pb_4()
            .flex_shrink_0()
            .child(
                div()
                    .id("composer")
                    .track_focus(&focus)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        window.focus(&this.composer_focus, cx);
                    }))
                    .on_key_down(cx.listener(Self::on_key_down))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme::surface())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(color)
                            .child(if is_empty {
                                "Написать в канал…".to_string()
                            } else {
                                text
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::MUTED))
                            .child("Enter — отправить"),
                    ),
            )
            .into_any()
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .bg(theme::bg())
            .text_color(rgb(theme::TEXT))
            .child(self.render_rail(cx))
            .child(self.render_sidebar(cx))
            .child(self.render_chat(cx))
    }
}

/// Что показать вместо пустой ленты: подсказка по делу, а не «нет сообщений».
fn empty_hint(online: bool, channel: Option<&Channel>) -> String {
    match (online, channel) {
        (false, _) => "Демо-режим. Задайте FD_TOKEN с токеном бота — и здесь появятся ваши серверы и сообщения. Инструкция: docs/ACCOUNT.md".to_string(),
        (true, Some(channel)) => match channel.kind {
            ChannelKind::Text => format!("#{} пуст — или история ещё грузится", channel.name),
            ChannelKind::Voice => "Голосовой канал: звук появится вместе с голосовым транспортом".to_string(),
        },
        (true, None) => "Подключаюсь к Discord…".to_string(),
    }
}

fn section_label(text: &'static str) -> impl IntoElement {
    div()
        .px_3()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(theme::MUTED))
        .child(text)
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}
