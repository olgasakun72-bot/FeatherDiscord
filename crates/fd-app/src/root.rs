//! Корневое представление: экраны приложения и сам чат.
//!
//! Экранов пять: знакомство при первом запуске, вход по токену, объяснение
//! про аккаунт Discord, настройки и чат. Переключение — одно поле `screen`,
//! отдельные сущности не нужны: так нет лишнего слоя и лишних кадров.
//!
//! Чат в двух режимах:
//! - **сеть** — есть токен бота (`FD_TOKEN` или файл), данные приходят из Discord
//!   через `fd_discord::Backend`, лента обновляется живыми событиями;
//! - **демо** — токена нет, показываем синтетику, чтобы окно не было пустым.
//!
//! Сеть никогда не выполняется в кадре отрисовки: фоновый поток складывает
//! события в канал, а UI раз в 50 мс забирает накопившееся. Поэтому скролл и
//! ввод не зависят от ответа Discord.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use fd_discord::{Backend, Command, Event, auth};
use fd_model::{Channel, ChannelKind, Delivery, Guild, Id, Message, User, demo};
use crate::{devices, screens};
use fd_ui::{fonts, theme, widgets};
use gpui::{
    AnyElement, ClickEvent, FocusHandle, KeyDownEvent, ListAlignment, ListState, SharedString,
    Window, div, list, prelude::*, px, rgb,
};

/// Сколько сообщений просим у REST за один раз.
const HISTORY_LIMIT: u16 = 50;

/// Как часто проверяем, не пришло ли что-то из сети.
const PUMP_INTERVAL: Duration = Duration::from_millis(50);

/// Какой экран показан.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Setup,
    Login,
    Register,
    Settings,
    Main,
}

/// Раздел настроек: слева навигация, справа содержимое — как в Discord.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Account,
    Voice,
    Appearance,
    Notifications,
    Plugins,
    About,
}

/// Личные настройки — сверху, настройки приложения — ниже.
const USER_TABS: [(SettingsTab, &str); 4] = [
    (SettingsTab::Account, "Аккаунт"),
    (SettingsTab::Voice, "Голос и видео"),
    (SettingsTab::Appearance, "Внешний вид"),
    (SettingsTab::Notifications, "Уведомления"),
];
const APP_TABS: [(SettingsTab, &str); 2] = [
    (SettingsTab::Plugins, "Плагины"),
    (SettingsTab::About, "О программе"),
];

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
    /// Откуда взят токен — показываем в настройках.
    account: String,
    /// Готовая ссылка «пригласить бота» — собирается из токена.
    invite: Option<String>,
    /// Сколько серверов бот видит по REST: `None` — снимок ещё не приехал.
    servers_seen: Option<usize>,
    /// Живо ли соединение gateway, и почему нет.
    gateway_alive: bool,
    gateway_error: Option<String>,
    /// Ошибка загрузки серверов через REST (не путать с «серверов нет»).
    snapshot_error: Option<String>,
    /// Предупреждение от сети: показывается полоской над композером.
    note: Option<String>,

    // --- экраны вне чата
    screen: Screen,
    settings_tab: SettingsTab,
    setup_step: u8,
    devices: Vec<String>,
    device_ix: usize,
    token_draft: String,
    token_focus: FocusHandle,
    editing: bool,
    login_error: Option<String>,
    logging_in: bool,
    /// Проверка токена идёт в отдельном потоке; здесь появляется результат.
    pending: Option<(String, Receiver<anyhow::Result<User>>)>,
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

        let screen = if network.is_some() {
            Screen::Main
        } else {
            Screen::Setup
        };
        let account = network
            .as_ref()
            .map(|backend| backend.account.clone())
            .unwrap_or_else(|| "токена нет".to_string());
        let invite = fd_discord::load_token().and_then(|(token, _)| auth::invite_url(&token));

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
            account,
            invite,
            servers_seen: None,
            gateway_alive: false,
            gateway_error: None,
            snapshot_error: None,
            note: None,
            screen,
            settings_tab: SettingsTab::Account,
            setup_step: 0,
            devices: devices::input_devices(),
            device_ix: 0,
            token_draft: String::new(),
            token_focus: cx.focus_handle(),
            editing: false,
            login_error: None,
            logging_in: false,
            pending: None,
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
                .update(cx, |root, cx| root.tick(cx))
                .unwrap_or(false);
            if !alive {
                break;
            }
        })
        .detach();
    }

    /// Один тик: события сети, результат проверки токена, перерисовка.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;

        for event in self.take_events() {
            self.apply(event);
            changed = true;
        }

        if self.poll_login() {
            changed = true;
        }

        if changed {
            cx.notify();
        }
        true
    }

    /// Забирает результат проверки токена, если он уже пришёл.
    fn poll_login(&mut self) -> bool {
        let result = match self.pending.as_ref() {
            Some((_, receiver)) => match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("проверка токена прервалась")))
                }
            },
            None => None,
        };

        let Some(result) = result else {
            return false;
        };
        let Some((token, _)) = self.pending.take() else {
            return false;
        };

        self.logging_in = false;
        match result {
            Ok(user) => {
                if let Err(error) = auth::save_token(&token) {
                    eprintln!("токен не сохранён: {error:#}");
                }
                self.me = user;
                self.token_draft.clear();
                self.login_error = None;

                // Демо-данные больше не нужны: сейчас приедут настоящие серверы.
                self.reset_network_state();

                self.invite = auth::invite_url(&token);
                self.status = "подключаюсь к Discord…".to_string();
                self.network = Backend::start();

                match self.network.as_ref() {
                    Some(backend) => {
                        self.account = backend.account.clone();
                        self.screen = Screen::Main;
                    }
                    None => {
                        self.status = "сеть не запустилась".to_string();
                        self.login_error = Some(
                            "токен сохранён, но сеть не запустилась — перезапустите клиент"
                                .to_string(),
                        );
                        self.screen = Screen::Login;
                    }
                }
            }
            Err(error) => {
                self.login_error = Some(format!("{error:#}"));
            }
        }
        true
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
            Event::Message(message) => {
                // Без Message Content Intent текст приходит пустым: пустые
                // строки в ленте выглядят как поломка, поэтому пропускаем.
                if !message.content.trim().is_empty() {
                    self.push_live(message);
                }
            }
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
            Event::Gateway { alive, detail } => {
                self.gateway_alive = alive;
                self.gateway_error = detail;
            }
            Event::Snapshot { total, error } => {
                self.servers_seen = Some(total);
                self.snapshot_error = error;
            }
            Event::Note(text) => self.note = Some(text),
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

    // ------------------------------------------------------------------
    // Экраны вне чата
    // ------------------------------------------------------------------

    fn on_token_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        // Shift ввод не блокирует: в токене бота есть заглавные буквы.
        let shortcut =
            modifiers.control || modifiers.alt || modifiers.platform || modifiers.function;
        let paste = shortcut && key.eq_ignore_ascii_case("v");

        match key {
            "enter" => {
                self.submit_login(cx);
                return;
            }
            "escape" => {
                self.editing = false;
                cx.notify();
                return;
            }
            "backspace" => {
                if shortcut {
                    self.token_draft.clear();
                } else {
                    self.token_draft.pop();
                }
            }
            _ if paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    // Токен — одна строка; переносы из буфера только мешают.
                    self.token_draft.push_str(text.trim());
                }
            }
            _ => {
                if !shortcut {
                    if let Some(text) = event.keystroke.key_char.as_ref() {
                        self.token_draft.push_str(text);
                    }
                }
            }
        }

        cx.notify();
    }

    /// Вставка токена из буфера: один клик вместо Ctrl+V и Enter.
    fn paste_token(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.login_error = Some("в буфере нет текста".to_string());
            cx.notify();
            return;
        };

        let token = text.trim().to_string();
        if token.is_empty() {
            self.login_error = Some("в буфере нет текста".to_string());
            cx.notify();
            return;
        }

        self.token_draft = token;
        self.editing = true;
        // Сразу проверяем: вставил и всё, отдельной кнопки не нужно.
        self.submit_login(cx);
    }

    /// Проверка токена: сеть уходит в отдельный поток, результат подхватит
    /// `poll_login` в очередном тике.
    fn submit_login(&mut self, cx: &mut Context<Self>) {
        if self.logging_in {
            return;
        }

        let token = self.token_draft.trim().to_string();
        if token.is_empty() {
            self.login_error = Some("введите токен бота".to_string());
            cx.notify();
            return;
        }

        self.login_error = None;
        self.logging_in = true;

        let (sender, receiver) = std::sync::mpsc::channel();
        let attempt = token.clone();
        std::thread::spawn(move || {
            let _ = sender.send(auth::verify_blocking(&attempt));
        });

        self.pending = Some((token, receiver));
        cx.notify();
    }

    /// Сбрасывает всё, что пришло из сети: после входа, выхода и переподключения.
    fn reset_network_state(&mut self) {
        self.network = None;
        self.guilds.clear();
        self.guild_ix = 0;
        self.channel_ix = 0;
        self.servers_seen = None;
        self.gateway_alive = false;
        self.gateway_error = None;
        self.snapshot_error = None;
        self.note = None;
        self.set_messages(Vec::new());
    }

    /// Перезапуск сети: то же, что «выключить и включить», но без потери токена.
    fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.reset_network_state();
        self.me = demo::me();
        self.status = "переподключаюсь…".to_string();
        self.network = Backend::start();
        if self.network.is_none() {
            self.status = "токена нет".to_string();
            self.screen = Screen::Login;
        }
        cx.notify();
    }

    fn logout(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = auth::clear_token() {
            eprintln!("токен удалить не удалось: {error:#}");
        }

        self.reset_network_state();
        self.me = demo::me();
        self.account = "токена нет".to_string();
        self.invite = None;
        self.status = String::new();
        self.screen = Screen::Login;
        cx.notify();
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
            .child(
                div()
                    .id("user-panel")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.screen = Screen::Settings;
                        cx.notify();
                    }))
                    .child(widgets::user_panel(&self.me)),
            )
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
            self.render_empty_feed(channel, cx)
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

        let mut column = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::bg())
            .child(header)
            .child(feed);

        // Предупреждение сети — полоской над композером: его видно всегда,
        // в отличие от строки статуса, которую перетирают новые события.
        if let Some(note) = self.note.clone() {
            column = column.child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py(px(6.))
                    .bg(rgb(theme::PANEL))
                    .text_xs()
                    .line_height(px(16.))
                    .text_color(rgb(theme::ERROR))
                    .whitespace_normal()
                    .child(note),
            );
        }

        column.child(self.render_composer(cx)).into_any()
    }

    /// Пустая лента. Показываем ровно то, что случилось: демо, ошибку REST,
    /// мёртвый gateway или «бота не позвали». Это разные проблемы и лечатся
    /// они по-разному, поэтому и тексты разные.
    fn render_empty_feed(
        &mut self,
        channel: Option<Channel>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let online = self.network.is_some();
        let snapshot_error = self.snapshot_error.clone();
        let gateway_error = self.gateway_error.clone();
        let no_servers = self.servers_seen == Some(0);
        let invite = if online && no_servers {
            self.invite.clone()
        } else {
            None
        };

        let mut panel = div().max_w(px(460.)).flex().flex_col().gap(px(10.));

        if !online {
            panel = panel.child(
                div()
                    .text_sm()
                    .line_height(px(20.))
                    .text_color(rgb(theme::MUTED))
                    .whitespace_normal()
                    .child(empty_hint(false, channel.as_ref())),
            );
        } else if let Some(error) = snapshot_error {
            // REST не ответил: это не «серверов нет», а «не смогли узнать».
            panel = panel
                .child(screens::title("Серверы не загрузились"))
                .child(screens::error(&error))
                .child(screens::body(
                    "Список серверов приходит из REST. Если токен отозван или Discord недоступен, серверов не будет — попробуйте ещё раз, а если не поможет, войдите с новым токеном.",
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().w(px(220.)).child(
                                screens::primary("Повторить")
                                    .id("empty-retry")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.reconnect(cx);
                                    })),
                            ),
                        )
                        .child(
                            screens::ghost("Сменить токен")
                                .id("empty-retoken")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.token_draft.clear();
                                    this.login_error = None;
                                    this.editing = true;
                                    this.screen = Screen::Login;
                                    window.focus(&this.token_focus, cx);
                                    cx.notify();
                                })),
                        ),
                );
        } else if let Some(url) = invite {
            panel = panel
                .child(screens::title("Бот пока не на серверах"))
                .child(screens::body(
                    "Пусто, потому что бота не пригласили ни на один сервер. Кнопка ниже открывает приглашение с нужными правами — сервер появится в списке сам, перезапускать ничего не нужно.",
                ))
                .child(
                    div().w(px(300.)).child(
                        screens::primary("Добавить бота на сервер")
                            .id("invite-bot")
                            .on_click(cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                                cx.open_url(&url);
                            })),
                    ),
                )
                .child(
                    screens::link("Инструкция целиком")
                        .id("invite-doc")
                        .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                            cx.open_url(
                                "https://github.com/olgasakun72-bot/FeatherDiscord/blob/main/docs/ACCOUNT.md",
                            );
                        })),
                );
        } else if let Some(error) = gateway_error {
            // REST работает, живое соединение — нет: история и отправка живы.
            panel = panel
                .child(screens::title("Живое соединение потеряно"))
                .child(screens::error(&error))
                .child(screens::body(
                    "Серверы, каналы и история работают через REST — отправка тоже. Живые сообщения приедут, когда соединение восстановится само.",
                ))
                .child(
                    div().w(px(220.)).child(
                        screens::primary("Переподключиться")
                            .id("empty-reconnect")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.reconnect(cx);
                            })),
                    ),
                );
        } else {
            panel = panel.child(
                div()
                    .text_sm()
                    .line_height(px(20.))
                    .text_color(rgb(theme::MUTED))
                    .whitespace_normal()
                    .child(empty_hint(true, channel.as_ref())),
            );
        }

        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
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
        // Канала может не быть вовсе — тогда подсказка без решётки и прочерка.
        let placeholder = if channel_name.is_empty() {
            "Написать сообщение".to_string()
        } else {
            format!("Написать в #{channel_name}")
        };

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
                            .child(if is_empty { placeholder } else { text }),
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

    /// Сам чат: рейл серверов, каналы, лента, участники.
    fn render_main(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .child(self.render_rail(cx))
            .child(self.render_sidebar(cx))
            .child(self.render_chat(cx))
            .child(self.render_members())
            .into_any()
    }

    /// Первый запуск: три шага вместо пустого окна с непонятной ошибкой.
    fn render_setup(&mut self, cx: &mut Context<Self>) -> AnyElement {
        const STEPS: u8 = 3;
        let step = self.setup_step.min(STEPS - 1);

        let mut card = screens::card()
            .child(screens::label(&format!("НАСТРОЙКА · ШАГ {}/{STEPS}", step + 1)));

        match step {
            0 => {
                card = card
                    .child(screens::title("FeatherDiscord"))
                    .child(screens::subtitle(
                        "Нативный клиент Discord на Rust: GPU вместо Chromium, шумодав в микрофоне и вход по токену бота, а не аккаунта.",
                    ))
                    .child(screens::bullet("Один процесс и десятки мегабайт вместо сотен"))
                    .child(screens::bullet("Шумодав RNNoise и подавление эха"))
                    .child(screens::bullet("Вход от бота — правила Discord не нарушаются"))
                    .child(
                        screens::buttons().child(
                            screens::primary("Начать")
                                .id("setup-start")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.setup_step = 1;
                                    cx.notify();
                                })),
                        ),
                    );
            }
            1 => {
                card = card
                    .child(screens::title("Звук"))
                    .child(screens::subtitle(
                        "Микрофон нужен для голоса. Наушники обязательны: с колонками получится петля «микрофон → колонки → микрофон».",
                    ));

                if self.devices.is_empty() {
                    card = card.child(screens::error(
                        "Устройства ввода не найдены. Голос работать не будет, остальное — да.",
                    ));
                } else {
                    for (index, device) in self.devices.iter().enumerate() {
                        let selected = index == self.device_ix;
                        card = card.child(
                            div()
                                .id(("device", index))
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px_3()
                                .py(px(8.))
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(if selected {
                                    theme::ACTIVE
                                } else {
                                    theme::RAIL
                                }))
                                .text_sm()
                                .text_color(rgb(if selected {
                                    theme::TEXT
                                } else {
                                    theme::MUTED
                                }))
                                .child(if selected { "●" } else { "○" })
                                .child(device.clone())
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.device_ix = index;
                                    cx.notify();
                                })),
                        );
                    }
                }

                card = card.child(
                    screens::buttons()
                        .child(
                            screens::ghost("Назад")
                                .id("setup-audio-back")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.setup_step = 0;
                                    cx.notify();
                                })),
                        )
                        .child(div().flex_1())
                        .child(
                            screens::primary("Дальше")
                                .id("setup-audio-next")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.setup_step = 2;
                                    cx.notify();
                                })),
                        ),
                );
            }
            _ => {
                card = card
                    .child(screens::title("Готово"))
                    .child(screens::subtitle(
                        "Осталось войти. Нужен токен бота — как его получить, написано на следующем экране.",
                    ))
                    .child(
                        screens::buttons().child(
                            screens::primary("Войти")
                                .id("setup-login")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.screen = Screen::Login;
                                    this.editing = true;
                                    window.focus(&this.token_focus, cx);
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        screens::link("Посмотреть демо без входа").id("setup-demo").on_click(
                            cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.screen = Screen::Main;
                                this.status =
                                    "демо-режим: токена нет — см. docs/ACCOUNT.md".to_string();
                                this.open_demo_channel();
                                cx.notify();
                            }),
                        ),
                    );
            }
        }

        screens::backdrop().child(card).into_any()
    }

    fn render_login(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.token_focus.clone();
        let editing = self.editing;
        let value = self.token_draft.clone();

        let mut card = screens::card()
            .child(screens::title("Вход"))
            .child(screens::subtitle("Вставьте токен бота — клиент подключится к вашим серверам."))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(screens::label("ТОКЕН БОТА"))
                    .child(
                        screens::field(&value, "Вставьте токен (Ctrl+V)", editing)
                            .id("token-field")
                            .track_focus(&focus)
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.editing = true;
                                window.focus(&this.token_focus, cx);
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(Self::on_token_key)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                screens::link("Вставить из буфера")
                                    .id("login-paste")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.paste_token(cx);
                                    })),
                            )
                            .child(div().flex_1())
                            .child(screens::label("CTRL+V · ENTER")),
                    ),
            );

        if let Some(error) = self.login_error.clone() {
            card = card.child(screens::error(&error));
        }

        let label = if self.logging_in {
            "Проверяю…"
        } else {
            "Войти"
        };

        card = card
            .child(
                screens::primary(label)
                    .id("login-submit")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.submit_login(cx);
                    })),
            )
            .child(
                screens::buttons()
                    .child(
                        screens::link("Регистрация · где взять токен")
                            .id("login-help")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.screen = Screen::Register;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        screens::link("Демо без входа")
                            .id("login-demo")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.screen = Screen::Main;
                                this.status = "демо-режим: токена нет — см. docs/ACCOUNT.md"
                                    .to_string();
                                this.open_demo_channel();
                                cx.notify();
                            })),
                    ),
            );

        screens::backdrop().child(card).into_any()
    }

    /// Здесь честно: аккаунт Discord регистрируется только на discord.com.
    /// Приложение, которое «регистрирует» аккаунт само, — это self-bot и бан.
    fn render_register(&mut self, cx: &mut Context<Self>) -> AnyElement {
        screens::backdrop()
            .child(
                screens::card()
                    .child(screens::title("Аккаунт и токен"))
                    .child(screens::body(
                        "Аккаунт Discord создаётся только на сайте Discord: сторонние приложения не могут регистрировать аккаунты — и не должны. Вход по логину и паролю аккаунта нарушает правила Discord и приводит к блокировке.",
                    ))
                    .child(screens::body(
                        "Поэтому FeatherDiscord работает от бота. Бот видит те серверы, куда его пригласили, и читает сообщения, на которые ему выдали права.",
                    ))
                    .child(screens::label("КАК ПОЛУЧИТЬ ТОКЕН"))
                    .child(screens::bullet(
                        "1. discord.com/developers/applications → New Application",
                    ))
                    .child(screens::bullet("2. Вкладка Bot → Reset Token → скопировать"))
                    .child(screens::bullet(
                        "3. Включить Message Content Intent, иначе текст сообщений будет пустым",
                    ))
                    .child(screens::bullet(
                        "4. OAuth2 → URL Generator: scope bot, права View Channels / Read History / Send Messages → пригласить бота на свои серверы",
                    ))
                    .child(
                        screens::buttons()
                            .child(
                                screens::ghost("Создать бота")
                                    .id("register-bot")
                                    .on_click(cx.listener(
                                        |_this, _: &ClickEvent, _window, cx| {
                                            cx.open_url(
                                                "https://discord.com/developers/applications",
                                            );
                                        },
                                    )),
                            )
                            .child(
                                screens::ghost("Создать аккаунт Discord")
                                    .id("register-account")
                                    .on_click(cx.listener(
                                        |_this, _: &ClickEvent, _window, cx| {
                                            cx.open_url("https://discord.com/register");
                                        },
                                    )),
                            ),
                    )
                    .child(
                        screens::link("← Назад ко входу").id("register-back").on_click(
                            cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.screen = Screen::Login;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .into_any()
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let name = self.me.name.clone();
        let account = self.account.clone();
        let devices = self.devices.clone();
        let device_ix = self.device_ix;
        let status = self.status.clone();
        let channel = self.current_channel().map(|channel| channel.name);
        let tab = self.settings_tab;

        let mut nav = screens::nav_column().child(screens::nav_header("НАСТРОЙКИ ПОЛЬЗОВАТЕЛЯ"));
        for (item, label) in USER_TABS {
            nav = nav.child(nav_item(item, label, tab == item, cx));
        }
        nav = nav.child(screens::nav_header("ПРИЛОЖЕНИЕ"));
        for (item, label) in APP_TABS {
            nav = nav.child(nav_item(item, label, tab == item, cx));
        }

        let title = match tab {
            SettingsTab::Account => "Мой аккаунт",
            SettingsTab::Voice => "Голос и видео",
            SettingsTab::Appearance => "Внешний вид",
            SettingsTab::Notifications => "Уведомления",
            SettingsTab::Plugins => "Плагины",
            SettingsTab::About => "О программе",
        };

        let mut panel = screens::settings_panel().child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().flex_1().child(screens::title(title)))
                .child(
                    screens::ghost("К чату")
                        .id("settings-back")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.screen = Screen::Main;
                            cx.notify();
                        })),
                ),
        );

        match tab {
            SettingsTab::Account => {
                let invite = self.invite.clone();

                panel = panel
                    .child(screens::body(&format!(
                        "{name} — бот: его именем подписаны сообщения, и он видит только те серверы, куда его пригласили."
                    )))
                    .child(screens::setting_row("Имя", &name))
                    .child(screens::setting_row("Вход", &account))
                    .child(screens::setting_row("Токен", "файл на этом компьютере, права 600"))
                    .child(screens::setting_row(
                        "Канал",
                        &channel.unwrap_or_else(|| "не выбран".to_string()),
                    ))
                    .child(screens::buttons()
                        .child(
                            screens::ghost("Сменить токен")
                                .id("settings-token")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.token_draft.clear();
                                    this.login_error = None;
                                    this.editing = true;
                                    this.screen = Screen::Login;
                                    window.focus(&this.token_focus, cx);
                                    cx.notify();
                                })),
                        )
                        .child(div().flex_1())
                        .child(
                            screens::ghost("Выйти из аккаунта")
                                .id("settings-logout")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.logout(cx);
                                })),
                        ))
                    .child(screens::body(
                        "Выход удаляет файл с токеном. Переменная окружения FD_TOKEN останется — её клиент не трогает.",
                    ));

                if let Some(url) = invite {
                    panel = panel
                        .child(screens::label("СЕРВЕРЫ"))
                        .child(screens::body("Позвать бота ещё на один сервер:"))
                        .child(
                            screens::ghost("Добавить бота на сервер")
                                .id("settings-invite")
                                .on_click(cx.listener(
                                    move |_this, _: &ClickEvent, _window, cx| {
                                        cx.open_url(&url);
                                    },
                                )),
                        );
                }
            }
            SettingsTab::Voice => {
                panel = panel
                    .child(screens::label("УСТРОЙСТВО ВВОДА"));

                if devices.is_empty() {
                    panel = panel.child(screens::error(
                        "Устройства ввода не найдены: текст работает, голос — нет.",
                    ));
                } else {
                    for (index, device) in devices.into_iter().enumerate() {
                        let selected = index == device_ix;
                        panel = panel.child(
                            screens::setting_row(
                                &device,
                                if selected { "выбран" } else { "выбрать" },
                            )
                            .id(("settings-device", index))
                            .cursor_pointer()
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.device_ix = index;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                }

                panel = panel
                    .child(screens::label("ОБРАБОТКА"))
                    .child(screens::setting_row("Шумодав", "RNNoise, включён"))
                    .child(screens::setting_row("Эхо", "подавление включено"))
                    .child(screens::setting_row("Кодек", "Opus, 48 кГц"))
                    .child(screens::body(
                        "Голосовой транспорт — следующий этап: сейчас клиент умеет текст, а устройства уже видит. Как устроен план — docs/COMPARISON.md.",
                    ));
            }
            SettingsTab::Appearance => {
                panel = panel
                    .child(screens::setting_row("Тема", "тёмная, как в Discord"))
                    .child(screens::setting_row("Шрифт", "Inter 4.1"))
                    .child(screens::setting_row("Плотность", "обычная"))
                    .child(screens::setting_row("Масштаб интерфейса", "100 %"))
                    .child(screens::body(
                        "Светлая тема появится вместе с настройками темы: сейчас палитра — это константы в fd-ui, чтобы кадр не пересобирался.",
                    ));
            }
            SettingsTab::Notifications => {
                panel = panel
                    .child(screens::setting_row("Уведомления о сообщениях", "выключены"))
                    .child(screens::setting_row("Звук упоминаний", "выключен"))
                    .child(screens::setting_row("Непрочитанные", "счётчик в канале"))
                    .child(screens::body(
                        "Уведомления требуют трея и системных тостов — это отдельный этап после голоса.",
                    ));
            }
            SettingsTab::Plugins => {
                panel = panel
                    .child(screens::body(
                        "Плагины — на WASM: загруженный модуль не может ни читать файлы, ни лезть в сеть, только рисовать и говорить с клиентом через маленькое API.",
                    ))
                    .child(screens::bullet("Свой плагин: один .wasm в папке plugins"))
                    .child(screens::bullet("Ошибка плагина не роняет клиент — он просто выключается"))
                    .child(screens::bullet("В комплекте: три демо-плагина из docs/PLAN.md"))
                    .child(screens::body(
                        "Статус: ещё не сделано. Сначала голос — так решено и записано в плане.",
                    ));
            }
            SettingsTab::About => {
                let gateway = if self.gateway_alive {
                    "подключено".to_string()
                } else if let Some(error) = self.gateway_error.clone() {
                    format!("нет: {error}")
                } else {
                    "нет данных".to_string()
                };
                let servers = match self.servers_seen {
                    Some(total) => format!("{total}"),
                    None => "ещё не загружены".to_string(),
                };
                let snapshot = match self.snapshot_error.clone() {
                    Some(error) => format!("ошибка: {error}"),
                    None => "без ошибок".to_string(),
                };
                let note = self
                    .note
                    .clone()
                    .unwrap_or_else(|| "нет".to_string());

                panel = panel
                    .child(screens::setting_row(
                        "FeatherDiscord",
                        concat!("v", env!("CARGO_PKG_VERSION")),
                    ))
                    .child(screens::setting_row("Сборка", &status))
                    .child(screens::label("СЕТЬ"))
                    .child(screens::setting_row("Gateway", &gateway))
                    .child(screens::setting_row("Серверов по REST", &servers))
                    .child(screens::setting_row("Снимок", &snapshot))
                    .child(screens::setting_row("Предупреждения", &note))
                    .child(screens::setting_row("UI", "GPUI, GPU-отрисовка"))
                    .child(screens::setting_row("Лицензия", "AGPL-3.0-or-later"))
                    .child(screens::buttons()
                        .child(
                            screens::ghost("Исходники")
                                .id("about-repo")
                                .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                                    cx.open_url("https://github.com/olgasakun72-bot/FeatherDiscord");
                                })),
                        )
                        .child(
                            screens::ghost("Релизы")
                                .id("about-releases")
                                .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                                    cx.open_url(
                                        "https://github.com/olgasakun72-bot/FeatherDiscord/releases",
                                    );
                                })),
                        ));
            }
        }

        div()
            .size_full()
            .flex()
            .bg(theme::bg())
            .child(nav)
            .child(panel)
            .into_any()
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = match self.screen {
            Screen::Setup => self.render_setup(cx),
            Screen::Login => self.render_login(cx),
            Screen::Register => self.render_register(cx),
            Screen::Settings => self.render_settings(cx),
            Screen::Main => self.render_main(cx),
        };

        div()
            .size_full()
            .font_family(fonts::FAMILY)
            .bg(theme::bg())
            .text_color(rgb(theme::TEXT))
            .child(screen)
    }
}

/// Пункт навигации настроек: сам себя переключает, поэтому живёт вне `screens`.
fn nav_item(tab: SettingsTab, label: &str, active: bool, cx: &mut Context<Root>) -> AnyElement {
    screens::nav_item(label, active)
        .id(("settings-tab", tab as usize))
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.settings_tab = tab;
            cx.notify();
        }))
        .into_any()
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
