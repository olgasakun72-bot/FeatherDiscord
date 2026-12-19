//! fd-voice-probe — отвечает на вопрос «заведётся ли голос из этой сети»
//! до того, как мы напишем аудио-стек.
//!
//! Что делает: логинится по токену, заходит в голосовой канал, проходит
//! IP discovery, выбирает протокол, получает SESSION_DESCRIPTION и слушает
//! UDP. В отчёте — задержки по шагам, режимы шифрования, требуется ли DAVE
//! и идут ли пакеты обратно.
//!
//! Чего не делает: не кодирует и не отправляет звук. Это следующий этап,
//! и он бессмысленен, пока не известен ответ на вопрос выше.

mod discovery;
mod gateway;
mod voice;
mod ws;

use std::time::{Duration, Instant};

use anyhow::{Context, Result};

const USAGE: &str = "\
fd-voice-probe — проверяет, доходит ли голосовой путь Discord из этой сети

Использование:
  FD_TOKEN=<токен> fd-voice-probe <guild_id> <channel_id> [--listen 15] [--dave]

Аргументы:
  <guild_id>     сервер, в чей голосовой канал заходим
  <channel_id>   сам голосовой канал (не текстовый)
  --listen N     сколько секунд слушать UDP после подключения (по умолчанию 15)
  --dave         объявить поддержку DAVE (max_dave_protocol_version=1), чтобы
                 сервер показал, требуется ли E2EE в этом канале

Токен берётся из переменной окружения FD_TOKEN. Для первого теста используйте
токен БОТА: его можно отозвать и он не превращает клиент в self-bot.
";

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("\n✗ {error:#}\n");
        std::process::exit(2);
    }
}

async fn run() -> Result<()> {
    let mut positional: Vec<String> = Vec::new();
    let mut listen = Duration::from_secs(15);
    let mut advertise_dave = false;

    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--dave" => advertise_dave = true,
            "--listen" => {
                let value = args.next().context("--listen требует число секунд")?;
                listen = Duration::from_secs(value.parse().context("--listen: не число")?);
            }
            other => positional.push(other.to_string()),
        }
    }

    let guild_id: u64 = positional
        .first()
        .context("нужен <guild_id> (см. --help)")?
        .parse()
        .context("guild_id: не число")?;
    let channel_id: u64 = positional
        .get(1)
        .context("нужен <channel_id> (см. --help)")?
        .parse()
        .context("channel_id: не число")?;
    let token = std::env::var("FD_TOKEN").context("нет переменной окружения FD_TOKEN")?;

    println!("FeatherDiscord · voice probe");
    println!("{}", "─".repeat(64));

    let started = Instant::now();
    let credentials = gateway::join(&token, guild_id, channel_id)
        .await
        .context("не удалось получить голосовые креды")?;
    println!(
        "[1/4] gateway         wss://gateway.discord.gg      ✓  {:>5} мс",
        started.elapsed().as_millis()
    );
    println!("      user_id {}", credentials.self_id);
    println!("      voice   {}", credentials.endpoint);

    let started = Instant::now();
    let report = voice::run(
        &credentials,
        &voice::Options {
            guild_id,
            listen,
            advertise_dave,
        },
    )
    .await
    .context("голосовая фаза не прошла")?;

    println!(
        "[2/4] voice ws        {:<28} ✓  {:>5} мс",
        report.url.replace("wss://", ""),
        started.elapsed().as_millis()
    );
    println!(
        "[3/4] udp discovery   {:<28} ✓  {:>5} мс",
        format!("{}:{}", report.external.address, report.external.port),
        report.udp_rtt.map(|rtt| rtt.as_millis()).unwrap_or(0)
    );
    println!(
        "[4/4] session         {:<28} ✓",
        report.session.mode
    );

    println!("{}", "─".repeat(64));
    println!("ssrc            {}", report.ready.ssrc);
    println!("ключ            {} байт", report.session.secret_key_len);
    println!("режимы          {}", report.ready.modes.join(", "));

    let has_mode = report.ready.modes.iter().any(|mode| mode == voice::MODE);
    if !has_mode {
        println!("                ⚠ {} нет в списке — клиент должен уметь больше", voice::MODE);
    }

    if report.session.dave_protocol_version > 0 {
        println!(
            "DAVE            v{} — в канале включён E2EE, без libdave звук не пойдёт",
            report.session.dave_protocol_version
        );
    } else {
        println!("DAVE            0 — в канале E2EE не требуется");
    }

    println!(
        "пакеты          {} за {:.0} с ({:.1} КБ)",
        report.packets,
        report.listen.as_secs_f64(),
        report.bytes as f64 / 1024.0
    );

    println!("{}", "─".repeat(64));
    if report.packets > 0 {
        println!("вердикт: UDP в обе стороны живой, медиа-путь есть.");
    } else {
        println!("вердикт: путь есть, но за это время никто не говорил (или обратный UDP режется).");
    }
    println!("следующий шаг: Opus + jitter buffer (приём), затем libdave при DAVE > 0.");

    Ok(())
}
