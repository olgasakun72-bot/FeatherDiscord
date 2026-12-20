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
use fd_ui::{fonts, theme, widgets};
use gpui::{
    AnyElement, ClickEvent, FocusHandle, KeyDownEvent, ListAlignment, ListState, SharedString,
    Window, div, list, prelude::*, px, rgb,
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
    /// Строки ленты: сообщения и разделители дат.
    rows: Rc<Vec<FeedRow>>,
    list_state: ListState,
    composer: String,
    composer_focus: FocusHandle,
    me: User,
    status: String,
    network: Option<Backend>,
}

/// Строка ленты: сообщение или разделитель дня.
#[derive(Clone)]
enum FeedRow {
    Divider(SharedString),
    Message(usize),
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
            rows: Rc::new(Vec::new()),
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
                    self.set_messages(messages);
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
            self.set_messages(Vec::new());
            self.status = "загружаю историю…".to_string();
        } else {
            self.open_demo_channel();
        }
    }

    fn open_demo_channel(&mut self) {
        let channel_id = self.current_channel_id().unwrap_or_default();
        let count = 200 + (self.guild_ix * 37 + self.channel_ix * 11) % 300;
        self.set_messages(demo::messages(channel_id, count));
    }

    fn push_live(&mut self, message: Message) {
        if self.current_channel_id() == Some(message.channel_id) {
            if self.messages.iter().any(|existing| existing.id == message.id) {
                return;
            }
            Rc::make_mut(&mut self.messages).push(message);
            self.rebuild_rows();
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

        self.rebuild_rows();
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

        self.rebuild_rows();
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
            .py(px(12.))
            .bg(theme::rail())
            .child(rail_slot(widgets::home_button(selected == usize::MAX)));

        rail = rail.child(
            div()
                .w_full()
                .flex()
                .justify_center()
                .py(px(6.))
                .child(widgets::rail_divider()),
        );

        for (index, guild) in guilds.into_iter().enumerate() {
            let is_selected = index == selected;
            rail = rail.child(rail_slot(
                div()
                    .id(("guild", index))
                    .w_full()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_guild(index);
                        cx.notify();
                    }))
                    .child(widgets::guild_icon(&guild, is_selected)),
            ));
        }

        rail
            .child(div().flex_1())
            .child(rail_slot(
                div()
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(theme::RAIL_ICON))
                    .text_lg()
                    .text_color(rgb(theme::ONLINE))
                    .hover(|style| style.bg(rgb(theme::ACCENT)).text_color(rgb(theme::ON_ACCENT)))
                    .child("+"),
            ))
            .into_any()
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let guild = self.guilds.get(self.guild_ix).cloned();
        let selected = self.channel_ix;

        let mut text_channels = div().flex().flex_col().px(px(8.));
        let mut voice_channels = div().flex().flex_col().px(px(8.));
        let mut has_voice = false;

        if let Some(guild) = guild.as_ref() {
            for (index, channel) in guild.channels.iter().cloned().enumerate() {
                let is_selected = index == selected;
                let row = div()
                    .id(("channel", index))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.select_channel(index);
                        cx.notify();
                    }))
                    .child(widgets::channel_row(&channel, is_selected));

                match channel.kind {
                    ChannelKind::Text => text_channels = text_channels.child(row),
                    ChannelKind::Voice => {
                        has_voice = true;
                        voice_channels = voice_channels.child(row);
                    }
                }
            }
        }

        let title = guild
            .as_ref()
            .map(|guild| guild.name.clone())
            .unwrap_or_else(|| "FeatherDiscord".to_string());

        let mut body = div()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .pt(px(8.))
            .child(widgets::section_label("ТЕКСТОВЫЕ КАНАЛЫ"))
            .child(text_channels);

        if has_voice {
            body = body
                .child(widgets::section_label("ГОЛОСОВЫЕ КАНАЛЫ"))
                .child(voice_channels);
        }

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
                    .justify_between()
                    .px_4()
                    .bg(rgb(theme::SIDEBAR))
                    .border_b_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::MUTED))
                            .child("▾"),
                    ),
            )
            .child(body)
            .child(widgets::user_panel(&self.me))
            .into_any()
    }

    fn render_chat(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let channel = self.current_channel();
        let title = channel
            .as_ref()
            .map(|channel| channel.name.clone())
            .unwrap_or_else(|| "—".to_string());
        let subtitle = self.status.clone();
        let member_count = self.members().len();

        let messages = self.messages.clone();
        let rows = self.rows.clone();
        let list_state = self.list_state.clone();

        let feed: AnyElement = if rows.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(px(440.))
                        .text_sm()
                        .text_color(rgb(theme::MUTED))
                        .child(empty_hint(self.network.is_some(), channel.as_ref())),
                )
                .into_any()
        } else {
            list(list_state, move |index, _window, _cx| match rows.get(index) {
                Some(FeedRow::Divider(label)) => widgets::date_divider(label),
                Some(FeedRow::Message(message_index)) => {
                    // Дата разрывает группировку: первое сообщение дня
                    // рисуется с аватаром, как в Discord.
                    let after_divider =
                        matches!(rows.get(index.wrapping_sub(1)), Some(FeedRow::Divider(_)));
                    let grouped = *message_index > 0
                        && !after_divider
                        && fd_model::is_grouped(&messages, *message_index);
                    widgets::message_row(&messages[*message_index], grouped)
                }
                None => div().into_any(),
            })
            .flex_1()
            .into_any()
        };

        let header = div()
            .h(px(theme::HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px_4()
            .bg(rgb(theme::CHAT))
            .border_b_1()
            .border_color(rgb(theme::DIVIDER))
            .child(
                div()
                    .text_lg()
                    .text_color(rgb(theme::MUTED))
                    .child("#"),
            )
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT))
                    .child(title),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(16.))
                    .bg(rgb(theme::ACTIVE)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .child(subtitle),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .child(format!("Участники · {member_count}")),
            )
            .child(
                div()
                    .w(px(144.))
                    .h(px(24.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(rgb(theme::RAIL))
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child("Поиск"),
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

    fn set_messages(&mut self, messages: Vec<Message>) {
        self.messages = Rc::new(messages);
        self.rebuild_rows();
    }

    /// Пересобирает строки ленты: перед первым сообщением каждого дня —
    /// разделитель с датой, как в Discord.
    fn rebuild_rows(&mut self) {
        let mut rows = Vec::with_capacity(self.messages.len() + 4);
        let mut last_day: Option<i64> = None;

        for (index, message) in self.messages.iter().enumerate() {
            let day = message.sent_at.div_euclid(86_400_000);
            if last_day != Some(day) {
                rows.push(FeedRow::Divider(
                    widgets::date_label(message.sent_at).into(),
                ));
                last_day = Some(day);
            }
            rows.push(FeedRow::Message(index));
        }

        self.rows = Rc::new(rows);
        self.list_state.reset(self.rows.len());
        self.list_state.scroll_to_end();
    }

    /// Список участников строится из авторов ленты и себя: отдельного
    /// запроса к Discord за участниками пока нет, а пустая колонка выглядит
    /// хуже неточной.
    fn members(&self) -> Vec<User> {
        let mut users = vec![self.me.clone()];
        for message in self.messages.iter() {
            if users.len() >= 64 {
                break;
            }
            if !users.iter().any(|user| user.id == message.author.id) {
                users.push(message.author.clone());
            }
        }
        users
    }

    fn render_members(&mut self) -> AnyElement {
        let members = self.members();
        let count = members.len();

        let mut list = div().flex().flex_col().px(px(8.)).gap(px(2.));
        for user in members {
            list = list.child(widgets::member_row(&user));
        }

        div()
            .w(px(theme::MEMBERS_WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::members())
            .child(
                div()
                    .h(px(theme::HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(theme::DIVIDER))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::MUTED))
                            .child(format!("УЧАСТНИКИ — {count}")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(widgets::section_label(&format!("В СЕТИ — {count}")))
                    .child(list),
            )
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
        let channel_name = self
            .current_channel()
            .map(|channel| channel.name)
            .unwrap_or_default();

        div()
            .px_4()
            .pt(px(8.))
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
                    .gap(px(12.))
                    .h(px(44.))
                    .px_4()
                    .rounded_md()
                    .bg(theme::surface())
                    .child(
                        div()
                            .size(px(24.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(theme::ACTIVE))
                            .text_base()
                            .text_color(rgb(theme::TEXT))
                            .child("+"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_base()
                            .text_color(color)
                            .child(if is_empty {
                                format!("Написать в #{channel_name}")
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
            .font_family(fonts::FAMILY)
            .bg(theme::bg())
            .text_color(rgb(theme::TEXT))
            .child(self.render_rail(cx))
            .child(self.render_sidebar(cx))
            .child(self.render_chat(cx))
            .child(self.render_members())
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

/// Обёртка для элемента рейла: одинаковая ширина и вертикальный отступ.
fn rail_slot(content: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .justify_center()
        .py(px(4.))
        .child(content)
        .into_any()
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}
