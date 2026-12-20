# FeatherDiscord

Лёгкий нативный клиент Discord на Rust + [GPUI](https://gpui.rs) (тот же
UI-стек, что у Discord Phoenix): GPU-отрисовка, без Chromium, с плагинным API
в духе Vencord.

- План и архитектура: [docs/PLAN.md](docs/PLAN.md)
- Что сделано в M0: [docs/M0.md](docs/M0.md)
- Транспорт, прокси и работа из-под блокировок: [docs/NETWORK.md](docs/NETWORK.md)
- Голос: щуп и план аудио-стека: [docs/VOICE.md](docs/VOICE.md)
- V1: exe, шумодав и что уже проверено: [docs/V1.md](docs/V1.md)
- Подключение своего Discord (бот и токен): [docs/ACCOUNT.md](docs/ACCOUNT.md)

## Скачать

Готовые бинари (Windows `.exe`, macOS, Linux) —
[v0.1.0](https://github.com/olgasakun72-bot/FeatherDiscord/releases/tag/v0.1.0):
`featherdiscord` и `fd-noise-monitor`. Подробности — [docs/V1.md](docs/V1.md).

## Быстрый старт

```sh
export FD_TOKEN="токен_бота"   # без него клиент покажет демо-данные
cargo run -p fd-app            # клиент: серверы, каналы, история, живые сообщения
cargo run -p fd-noise-monitor  # шумодав вживую: микрофон → наушники
```

Токен — только от **бота**, не от аккаунта: self-bot = бан. Как завести бота —
[docs/ACCOUNT.md](docs/ACCOUNT.md).

Нужны зависимости GPUI (см. [docs/M0.md](docs/M0.md#сборка)). С токеном клиент
показывает реальные серверы, каналы, историю и живые сообщения; без токена —
демо-данные, чтобы окно не было пустым.

## Статус

| Этап | Что | Готово |
|---|---|---|
| M0 | каркас workspace, окно, виртуальная лента, композер, демо-данные | ✅ |
| M1 | gateway + REST от бота (серверы, каналы, история, отправка) | 🟡 есть, без кэша и вложений |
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
