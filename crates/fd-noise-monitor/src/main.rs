//! fd-noise-monitor — «услышать шумодав» до того, как появится голосовой путь.
//!
//! Берёт микрофон, гоняет через `fd_audio::VoiceChain` и подаёт результат в
//! наушники. Разница между запуском с `--no-ns` и без него — это и есть разница
//! между «как в Discord» и «как в обычном звонке».
//!
//! Наушники обязательны: с колонками получится петля «микрофон → колонки →
//! микрофон», и она будет слышна независимо от шумодава.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig, SupportedStreamConfig};

use fd_audio::resample::LinearResampler;
use fd_audio::{VoiceChain, FRAME_SIZE, SAMPLE_RATE};

const USAGE: &str = "\
fd-noise-monitor — слышно, как работает шумодав FeatherDiscord

Использование:
  fd-noise-monitor [--no-ns] [--gain 1.0] [--seconds 0]

  --no-ns        выключить шумодав (для сравнения «до/после»)
  --gain N       усиление после шумодава, 1.0 = без изменений
  --seconds N    остановиться через N секунд (0 = до Ctrl+C)

Наушники обязательны, иначе будет акустическая петля.
";

fn main() {
    if let Err(error) = run() {
        eprintln!("\n✗ {error:#}\n");
        std::process::exit(2);
    }
}

fn run() -> Result<()> {
    let mut suppress = true;
    let mut gain = 1.0f32;
    let mut seconds = 0u64;

    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--no-ns" => suppress = false,
            "--gain" => {
                let value = args.next().context("--gain требует число")?;
                gain = value.parse().context("--gain: не число")?;
            }
            "--seconds" => {
                let value = args.next().context("--seconds требует число")?;
                seconds = value.parse().context("--seconds: не число")?;
            }
            other => bail!("неизвестный аргумент: {other} (см. --help)"),
        }
    }

    let host = cpal::default_host();
    let input = host
        .default_input_device()
        .context("нет устройства ввода (микрофона)")?;
    let output = host
        .default_output_device()
        .context("нет устройства вывода (наушников)")?;

    let input_supported = input
        .default_input_config()
        .context("микрофон не отдаёт конфигурацию по умолчанию")?;
    let output_supported = output
        .default_output_config()
        .context("устройство вывода не отдаёт конфигурацию по умолчанию")?;

    println!("FeatherDiscord · noise monitor");
    println!("{}", "─".repeat(64));
    println!(
        "микрофон   {} · {} Гц · {} кан. · {:?}",
        device_name(&input),
        input_supported.sample_rate(),
        input_supported.channels(),
        input_supported.sample_format()
    );
    println!(
        "наушники   {} · {} Гц · {} кан. · {:?}",
        device_name(&output),
        output_supported.sample_rate(),
        output_supported.channels(),
        output_supported.sample_format()
    );
    println!(
        "шумодав    {}",
        if suppress {
            "RNNoise включён"
        } else {
            "выключен (--no-ns)"
        }
    );
    println!("{}", "─".repeat(64));

    let supported_formats = |format: SampleFormat| format == SampleFormat::F32 || format == SampleFormat::I16;
    if !supported_formats(input_supported.sample_format())
        || !supported_formats(output_supported.sample_format())
    {
        bail!(
            "поддерживаются только f32/i16, а у устройств {:?} и {:?}. Пришлите этот вывод — добавим формат.",
            input_supported.sample_format(),
            output_supported.sample_format()
        );
    }

    // Секунда звука в очереди: если вывод отстаёт, лишние сэмплы отбрасываются,
    // а не копятся в задержку.
    let (producer, consumer) = sync_channel::<f32>(SAMPLE_RATE as usize);
    let xruns = Arc::new(AtomicU64::new(0));

    let input_stream = build_input(
        &input,
        &input_supported,
        producer,
        suppress,
        gain,
        xruns.clone(),
    )?;
    let output_stream = build_output(&output, &output_supported, consumer, xruns.clone())?;

    input_stream.play().context("не удалось запустить вход")?;
    output_stream.play().context("не удалось запустить выход")?;

    println!("говорите. Ctrl+C — выход");
    if seconds > 0 {
        println!("остановлюсь сам через {seconds} с");
        std::thread::sleep(Duration::from_secs(seconds));
    } else {
        loop {
            std::thread::sleep(Duration::from_secs(3_600));
        }
    }

    drop(input_stream);
    drop(output_stream);

    println!("{}", "─".repeat(64));
    println!("сбоев буфера: {}", xruns.load(Ordering::Relaxed));

    Ok(())
}

/// cpal 0.18 отдаёт не имя, а описание устройства.
fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|_| "?".to_string())
}

fn build_input(
    device: &cpal::Device,
    supported: &SupportedStreamConfig,
    producer: SyncSender<f32>,
    suppress: bool,
    gain: f32,
    xruns: Arc<AtomicU64>,
) -> Result<cpal::Stream> {
    let config: StreamConfig = supported.config();
    let channels = config.channels as usize;

    let mut chain = VoiceChain::with_options(suppress, gain, Default::default());
    let mut resampler = LinearResampler::new(config.sample_rate, SAMPLE_RATE);
    let mut mono: Vec<f32> = Vec::with_capacity(4096);
    let mut pending: Vec<f32> = Vec::with_capacity(FRAME_SIZE * 4);
    let mut frame = vec![0.0f32; FRAME_SIZE];
    let mut processed = vec![0.0f32; FRAME_SIZE];

    let on_error = move |error: cpal::Error| {
        eprintln!("вход: {error}");
        xruns.fetch_add(1, Ordering::Relaxed);
    };

    let stream = match supported.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                downmix(&mut mono, data, channels, |sample| sample);
                let resampled = resampler.process(&mono);
                mono.clear();
                push_frames(&mut pending, &resampled, &mut frame, &mut processed, &mut chain, &producer);
            },
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                downmix(&mut mono, data, channels, |sample| sample as f32 / 32_768.0);
                let resampled = resampler.process(&mono);
                mono.clear();
                push_frames(&mut pending, &resampled, &mut frame, &mut processed, &mut chain, &producer);
            },
            on_error,
            None,
        ),
        other => bail!("входной формат {other:?} не поддерживается"),
    };

    stream.context("не удалось открыть входной поток")
}

fn build_output(
    device: &cpal::Device,
    supported: &SupportedStreamConfig,
    consumer: Receiver<f32>,
    xruns: Arc<AtomicU64>,
) -> Result<cpal::Stream> {
    let config: StreamConfig = supported.config();
    let channels = config.channels as usize;
    let mut resampler = LinearResampler::new(SAMPLE_RATE, config.sample_rate);
    let mut mono: Vec<f32> = Vec::with_capacity(8192);

    let on_error = move |error: cpal::Error| {
        eprintln!("выход: {error}");
        xruns.fetch_add(1, Ordering::Relaxed);
    };

    let stream = match supported.sample_format() {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let frames = data.len() / channels.max(1);
                collect(&consumer, &mut mono, frames);
                let resampled = resampler.process(&mono);
                write_mono(data, channels, &resampled, |sample| sample);
            },
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                let frames = data.len() / channels.max(1);
                collect(&consumer, &mut mono, frames);
                let resampled = resampler.process(&mono);
                write_mono(data, channels, &resampled, |sample| {
                    (sample.clamp(-1.0, 1.0) * 32_767.0) as i16
                });
            },
            on_error,
            None,
        ),
        other => bail!("выходной формат {other:?} не поддерживается"),
    };

    stream.context("не удалось открыть выходной поток")
}

/// Складывает многоканальный вход в моно.
fn downmix<T: Copy>(mono: &mut Vec<f32>, data: &[T], channels: usize, to_f32: impl Fn(T) -> f32) {
    let channels = channels.max(1);
    for frame in data.chunks(channels) {
        let sum: f32 = frame.iter().map(|sample| to_f32(*sample)).sum();
        mono.push(sum / frame.len().max(1) as f32);
    }
}

/// Режет поток на кадры по 480 сэмплов и прогоняет через шумодав.
fn push_frames(
    pending: &mut Vec<f32>,
    incoming: &[f32],
    frame: &mut [f32],
    processed: &mut [f32],
    chain: &mut VoiceChain,
    producer: &SyncSender<f32>,
) {
    pending.extend_from_slice(incoming);

    while pending.len() >= FRAME_SIZE {
        frame.copy_from_slice(&pending[..FRAME_SIZE]);
        pending.drain(..FRAME_SIZE);

        chain.process_frame(frame, processed);

        for sample in processed.iter().copied() {
            let _ = producer.try_send(sample);
        }
    }
}

fn collect(consumer: &Receiver<f32>, mono: &mut Vec<f32>, frames: usize) {
    mono.clear();
    for _ in 0..frames {
        mono.push(consumer.try_recv().unwrap_or(0.0));
    }
}

fn write_mono<T>(data: &mut [T], channels: usize, mono: &[f32], to_sample: impl Fn(f32) -> T) {
    let channels = channels.max(1);
    for (index, slot) in data.iter_mut().enumerate() {
        let sample = mono.get(index / channels).copied().unwrap_or(0.0);
        *slot = to_sample(sample.clamp(-1.0, 1.0));
    }
}
