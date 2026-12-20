//! Вход: проверка токена и его хранение.
//!
//! Проверка — это `GET /users/@me` своим токеном: если Discord вернул
//! пользователя, токен живой. Вызов блокирующий, его место — фоновый поток:
//! интерфейс не должен ждать сеть.

use std::path::PathBuf;

use anyhow::{Context, Result};
use fd_model::User;

use crate::rest::Rest;
use crate::token_path;

/// Проверяет токен и возвращает владельца бота.
pub fn verify_blocking(token: &str) -> Result<User> {
    let token = token.trim().to_string();
    if token.is_empty() {
        anyhow::bail!("токен пустой");
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("не удалось создать рантайм для проверки токена")?;

    runtime.block_on(async move {
        let rest = Rest::new(token.clone())?;
        let raw = match rest.me().await {
            Ok(raw) => raw,
            Err(bot_error) => {
                // Вторая попытка — тем же токеном, но без `Bot`-префикса.
                // Если так Discord отвечает, значит это токен аккаунта:
                // говорим прямо, что за такое банят, а не «401 Unauthorized».
                let as_user = Rest::as_user(token)?;
                return match as_user.me().await {
                    Ok(_) => anyhow::bail!(
                        "это токен пользователя, а не бота. Вход аккаунтом (self-bot) запрещён правилами Discord и приводит к блокировке. Нужен токен бота: discord.com/developers/applications → Bot → Reset Token."
                    ),
                    Err(_) => Err(bot_error),
                };
            }
        };
        raw.to_model().context("Discord вернул пользователя без id")
    })
}

/// Права, которых хватает клиенту: видеть каналы, читать историю, писать.
const INVITE_PERMISSIONS: u64 = 1024 + 2048 + 65536;

/// Ссылка «пригласить бота на сервер». Id приложения совпадает с id бота, а id
/// закодирован в первой части токена — поэтому человеку не нужно ничего искать
/// в портале: кнопка собирается из уже вставленного токена.
pub fn invite_url(token: &str) -> Option<String> {
    let app_id = bot_user_id(token)?;
    Some(format!(
        "https://discord.com/oauth2/authorize?client_id={app_id}&scope=bot&permissions={INVITE_PERMISSIONS}"
    ))
}

/// Id бота из токена: первая часть — это base64url от десятичного id.
pub fn bot_user_id(token: &str) -> Option<u64> {
    let first = token.trim().split('.').next()?;
    let bytes = base64url_decode(first)?;
    let text = std::str::from_utf8(&bytes).ok()?;
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Без внешних зависимостей: декодировать надо один короткий сегмент.
fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4 + 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;

    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;

        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }

    Some(out)
}

/// Кладёт токен в файл конфигурации — чтобы следующий запуск был уже с входом.
pub fn save_token(token: &str) -> Result<PathBuf> {
    let path = token_path().context("не удалось определить путь к конфигурации")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("не удалось создать {}", parent.display()))?;
    }
    std::fs::write(&path, token.trim())
        .with_context(|| format!("не удалось записать {}", path.display()))?;

    // На Unix токен не должен быть читаемым всем: это ключ к аккаунту.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }

    Ok(path)
}

/// Забыть токен: файл удаляется, переменная окружения не трогается.
pub fn clear_token() -> Result<()> {
    let Some(path) = token_path() else {
        return Ok(());
    };

    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("не удалось удалить {}", path.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_token_is_rejected_before_any_network() {
        let error = verify_blocking("   ").expect_err("пустой токен должен отвергаться");
        assert!(error.to_string().contains("пустой"), "{error}");
    }

    #[test]
    fn bot_id_is_read_from_token() {
        // Первая часть — base64url от «1074924836596537328»; остальные части
        // токена для разбора id не нужны, поэтому их и нет.
        let token = "MTA3NDkyNDgzNjU5NjUzNzMyOA";
        assert_eq!(bot_user_id(token), Some(1_074_924_836_596_537_328));
    }

    #[test]
    fn invite_url_points_at_the_bot() {
        let token = "MTIzNDU2Nzg5MDEyMzQ1Njc4OQ";
        let url = invite_url(token).expect("ссылка приглашения");
        assert!(url.contains("client_id=1234567890123456789"), "{url}");
        assert!(url.contains("scope=bot"), "{url}");
        assert!(url.contains("permissions=68608"), "{url}");
    }

    #[test]
    fn garbage_token_has_no_invite() {
        assert_eq!(invite_url("не-токен"), None);
        assert_eq!(invite_url(""), None);
        assert_eq!(invite_url("...."), None);
    }

    #[test]
    fn base64url_decodes_url_safe_alphabet() {
        assert_eq!(base64url_decode("-_8").as_deref(), Some(&[0xfb, 0xff][..]));
    }
}
