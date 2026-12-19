//! Корневое представление: рейл серверов, сайдбар каналов, лента, композер.
//!
//! Состояние намеренно плоское: в M1 оно переедет в store с подписками, а пока
//! важно, что все горячие пути (скролл, ввод) не трогают сеть и диск.

use std::rc::Rc;

use fd_model::{demo, Channel, ChannelKind, Delivery, Guild, Message};
use fd_ui::{theme, widgets};
use gpui::{
    AnyElement, ClickEvent, FocusHandle, KeyDownEvent, ListAlignment, ListState, Window, div, list,
    prelude::*, px, rgb,
};

pub struct Root {
    guilds: Vec<Guild>,
    guild_ix: usize,
    channel_ix: usize,
    /// `Rc`, чтобы кадр не копировал ленту: список забирает её по ссылке.
    messages: Rc<Vec<Message>>,
    list_state: ListState,
    composer: String,
    composer_focus: FocusHandle,
}

impl Root {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let guilds = demo::guilds();
        let first_channel = guilds
            .first()
            .and_then(|guild| guild.channels.first())
            .map(|channel| channel.id)
            .unwrap_or_default();
        let messages = demo::messages(first_channel, 500);

        Self {
            guilds,
            guild_ix: 0,
            channel_ix: 0,
            list_state: ListState::new(messages.len(), ListAlignment::Bottom, px(600.)),
            messages: Rc::new(messages),
            composer: String::new(),
            composer_focus: cx.focus_handle(),
        }
    }

    /// Нужен `main`, чтобы поставить фокус в композер после открытия окна.
    pub fn focus_handle(&self) -> FocusHandle {
        self.composer_focus.clone()
    }

    fn current_channel(&self) -> Option<Channel> {
        self.guilds
            .get(self.guild_ix)
            .and_then(|guild| guild.channels.get(self.channel_ix))
            .cloned()
    }

    fn select_guild(&mut self, index: usize) {
        if index == self.guild_ix || index >= self.guilds.len() {
            return;
        }
        self.guild_ix = index;
        self.channel_ix = 0;
        self.load_channel();
    }

    fn select_channel(&mut self, index: usize) {
        if index == self.channel_ix {
            return;
        }
        self.channel_ix = index;
        self.load_channel();
    }

    /// В M1 заменится реальной подгрузкой из SQLite + REST, пока — демо.
    fn load_channel(&mut self) {
        let count = 200 + (self.guild_ix * 37 + self.channel_ix * 11) % 300;
        let channel_id = self.current_channel().map(|c| c.id).unwrap_or_default();
        self.messages = Rc::new(demo::messages(channel_id, count));
        self.list_state.reset(self.messages.len());
        self.list_state.scroll_to_end();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(channel) = self.current_channel() else {
            return;
        };
        let sent_at = unix_ms();

        Rc::make_mut(&mut self.messages).push(Message {
            id: sent_at as u64,
            channel_id: channel.id,
            author: demo::me(),
            content: text,
            sent_at,
            edited: false,
            // В M1 здесь будет реальный статус ответа REST.
            delivery: Delivery::Pending,
        });

        self.list_state.reset(self.messages.len());
        self.list_state.scroll_to_end();
        self.composer.clear();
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

        // M0: простой ввод по символам, без IME и выделения.
        // Полноценный `EntityInputHandler` (вставка, selection, IME) — M2.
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
        let guild = self.guilds[self.guild_ix].clone();
        let selected = self.channel_ix;

        let mut channels = div().flex().flex_col().gap_1().px_2();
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
                            .child(guild.name.clone()),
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
        let subtitle = channel
            .as_ref()
            .map(channel_subtitle)
            .unwrap_or_else(String::new);

        let messages = self.messages.clone();
        let list_state = self.list_state.clone();

        let feed = list(list_state, move |index, _window, _cx| {
            let grouped = fd_model::is_grouped(&messages, index);
            widgets::message_row(&messages[index], grouped)
        })
        .flex_1();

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

fn channel_subtitle(channel: &Channel) -> String {
    match channel.kind {
        ChannelKind::Text if channel.unread > 0 => {
            format!("{} непрочитанных · демо-данные, сеть не подключена", channel.unread)
        }
        ChannelKind::Text => "демо-данные, сеть не подключена".to_string(),
        ChannelKind::Voice => "голосовой канал · голос появится в M4".to_string(),
    }
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}
