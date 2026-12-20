//! Встроенный шрифт интерфейса.
//!
//! Discord рисует UI своим шрифтом (gg sans, приватный). Системный шрифт на
//! Linux — это чаще всего DejaVu Sans, и с ним любой макет выглядит как чужой
//! интерфейс: шире буквы, другая высота строки. Inter близок по метрикам и
//! распространяется под SIL OFL 1.1, поэтому лежит в бинаре, а не берётся из
//! системы.

use std::borrow::Cow;

use gpui::App;

/// Имя семейства внутри TTF — по нему шрифт ищут стили.
pub const FAMILY: &str = "Inter";

const REGULAR: &[u8] = include_bytes!("../assets/Inter-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../assets/Inter-Medium.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../assets/Inter-SemiBold.ttf");

/// Регистрирует шрифты в текстовой системе. Вызывается один раз при старте.
pub fn install(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(REGULAR),
        Cow::Borrowed(MEDIUM),
        Cow::Borrowed(SEMIBOLD),
    ];

    if let Err(error) = cx.text_system().add_fonts(fonts) {
        // Без шрифта интерфейс останется на системном: это не повод падать.
        eprintln!("не удалось загрузить Inter: {error}");
    }
}
