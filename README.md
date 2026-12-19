# FeatherDiscord

Лёгкий нативный клиент Discord на Rust + [GPUI](https://gpui.rs) (тот же
UI-стек, что у Discord Phoenix): GPU-отрисовка, без Chromium, с плагинным API
в духе Vencord.

- План и архитектура: [docs/PLAN.md](docs/PLAN.md)
- Что сделано в M0: [docs/M0.md](docs/M0.md)
- Транспорт, прокси и работа из-под блокировок: [docs/NETWORK.md](docs/NETWORK.md)
- Голос: щуп и план аудио-стека: [docs/VOICE.md](docs/VOICE.md)
- V1: exe, шумодав и что уже проверено: [docs/V1.md](docs/V1.md)

## Скачать

Готовые бинари (Windows `.exe`, macOS, Linux) —
[v0.1.0](https://github.com/olgasakun72-bot/FeatherDiscord/releases/tag/v0.1.0):
`featherdiscord` и `fd-noise-monitor`. Подробности — [docs/V1.md](docs/V1.md).

## Быстрый старт

```sh
cargo run -p fd-app            # клиент
cargo run -p fd-noise-monitor  # шумодав вживую: микрофон → наушники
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
| M4 | голос + DAVE E2EE | 🔬 щуп готов, транспорт нет |
| — | шумодав RNNoise + VAD + ресемплер | ✅ `fd-audio`, слышно через `fd-noise-monitor` |
| T1 | транспорт: SOCKS5/HTTP, DoH, split tunneling, диагностика | ⬜ |
| T2 | авто-выбор пути (прямо ↔ релей) и статус в UI | ⬜ |

## Правовое

Сторонние клиенты Discord нарушают его Terms of Service («unauthorized software
designed to modify the services»). Аккаунт может быть заблокирован. Проект не
предоставляет токенов, не автоматизирует действия и не обходит лимиты.
