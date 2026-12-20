//! Палитра и метрики — один в один с тёмной темой Discord.
//!
//! Значения взяты из официального клиента: отличаются на пару единиц, если
//! подбирать на глаз, и это видно сразу — «почти Discord» выглядит дешевле,
//! чем Discord.

use gpui::{Rgba, rgb};

// Фоны. В Discord у каждой колонки свой оттенок: рейл темнее сайдбара,
// сайдбар темнее чата.
pub const RAIL: u32 = 0x1e1f22;
pub const SIDEBAR: u32 = 0x2b2d31;
pub const CHAT: u32 = 0x313338;
pub const MEMBERS: u32 = 0x2b2d31;
pub const PANEL: u32 = 0x232428;
pub const SURFACE: u32 = 0x383a40;
pub const HOVER: u32 = 0x35373c;
pub const ACTIVE: u32 = 0x404249;
pub const DIVIDER: u32 = 0x1f2023;
pub const RAIL_ICON: u32 = 0x313338;

// Текст
pub const TEXT: u32 = 0xf2f3f5;
/// Текст сообщений в Discord чуть темнее заголовков — так лента не «звенит».
pub const BODY: u32 = 0xdbdee1;
pub const MUTED: u32 = 0x949ba4;
pub const ON_ACCENT: u32 = 0xffffff;

// Акценты
pub const ACCENT: u32 = 0x5865f2;
pub const ACCENT_HOVER: u32 = 0x4752c4;
pub const LINK: u32 = 0x00a8fc;
pub const LINK_HOVER: u32 = 0x33bffc;
pub const ERROR: u32 = 0xfa777c;
pub const BADGE: u32 = 0xf23f43;
pub const ONLINE: u32 = 0x23a55a;

// Метрики Discord: рейл 72, сайдбар 240, заголовок 48, аватар в ленте 40.
pub const RAIL_WIDTH: f32 = 72.0;
pub const SIDEBAR_WIDTH: f32 = 240.0;
pub const MEMBERS_WIDTH: f32 = 240.0;
pub const HEADER_HEIGHT: f32 = 48.0;
pub const AVATAR_SIZE: f32 = 40.0;
pub const CHANNEL_HEIGHT: f32 = 34.0;
pub const PANEL_HEIGHT: f32 = 52.0;

pub fn bg() -> Rgba {
    rgb(CHAT)
}

pub fn rail() -> Rgba {
    rgb(RAIL)
}

pub fn sidebar() -> Rgba {
    rgb(SIDEBAR)
}

pub fn members() -> Rgba {
    rgb(MEMBERS)
}

pub fn panel() -> Rgba {
    rgb(PANEL)
}

pub fn surface() -> Rgba {
    rgb(SURFACE)
}

pub fn hover() -> Rgba {
    rgb(HOVER)
}

pub fn active() -> Rgba {
    rgb(ACTIVE)
}

pub fn divider() -> Rgba {
    rgb(DIVIDER)
}

pub fn muted() -> Rgba {
    rgb(MUTED)
}

pub fn text() -> Rgba {
    rgb(TEXT)
}

pub fn body() -> Rgba {
    rgb(BODY)
}

pub fn link() -> Rgba {
    rgb(LINK)
}
