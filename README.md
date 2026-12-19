# FeatherDiscord

Лёгкий нативный клиент Discord на Rust + [GPUI](https://gpui.rs) (тот же
UI-стек, что у Discord Phoenix): GPU-отрисовка, без Chromium, с плагинным API
в духе Vencord.

- План и архитектура: [docs/PLAN.md](docs/PLAN.md)
- Что сделано в M0: [docs/M0.md](docs/M0.md)

## Быстрый старт

```sh
cargo run -p fd-app
```

Нужны зависимости GPUI (см. [docs/M0.md](docs/M0.md#сборка)). Сейчас окно
работает на демо-данных: сети и логина ещё нет — это M1.

## Статус

| Этап | Что | Готово |
|---|---|---|
| M0 | каркас workspace, окно, виртуальная лента, композер, демо-данные | ✅ |
| M1 | gateway, REST, SQLite-кэш, логин | ⬜ |
| M2 | нормальный ввод (IME), markdown, вложения, уведомления | ⬜ |
| M3 | плагины (WASM) + 3 демо-плагина | ⬜ |
| M4 | голос + DAVE E2EE | ⬜ |

## Правовое

Сторонние клиенты Discord нарушают его Terms of Service («unauthorized software
designed to modify the services»). Аккаунт может быть заблокирован. Проект не
предоставляет токенов, не автоматизирует действия и не обходит лимиты.
