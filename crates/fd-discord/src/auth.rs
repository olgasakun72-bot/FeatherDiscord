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
        let rest = Rest::new(token)?;
        let raw = rest.me().await?;
        raw.to_model().context("Discord вернул пользователя без id")
    })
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
}
