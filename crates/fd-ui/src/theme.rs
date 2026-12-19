//! Палитра и метрики. Одна точка правды для всего UI.

use gpui::{Rgba, rgb};

// Фон
pub const BG: u32 = 0x1a1b1e;
pub const RAIL: u32 = 0x111214;
pub const SIDEBAR: u32 = 0x1f2023;
pub const SURFACE: u32 = 0x2a2b30;
pub const SURFACE_ACTIVE: u32 = 0x35373d;
pub const DIVIDER: u32 = 0x0f1012;

// Текст
pub const TEXT: u32 = 0xe6e7ea;
pub const MUTED: u32 = 0x9a9ca3;
pub const ON_ACCENT: u32 = 0xffffff;

// Акценты
pub const ACCENT: u32 = 0x5865f2;
pub const BADGE: u32 = 0xed4245;
pub const ONLINE: u32 = 0x3ba55d;

// Метрики
pub const RAIL_WIDTH: f32 = 68.0;
pub const SIDEBAR_WIDTH: f32 = 240.0;
pub const HEADER_HEIGHT: f32 = 56.0;
pub const AVATAR_SIZE: f32 = 40.0;

pub fn bg() -> Rgba {
    rgb(BG)
}

pub fn rail() -> Rgba {
    rgb(RAIL)
}

pub fn sidebar() -> Rgba {
    rgb(SIDEBAR)
}

pub fn surface() -> Rgba {
    rgb(SURFACE)
}

pub fn surface_active() -> Rgba {
    rgb(SURFACE_ACTIVE)
}

pub fn divider() -> Rgba {
    rgb(DIVIDER)
}
