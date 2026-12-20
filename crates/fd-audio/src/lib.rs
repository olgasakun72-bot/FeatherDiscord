//! Аудио-конвейер FeatherDiscord.
//!
//! Здесь живёт всё, что происходит со звуком до кодека и после него:
//! шумоподавление (RNNoise), детектор речи, ресемплинг в 48 кГц и сборка
//! кадров по 10 мс — ровно то, что ждёт Opus и RTP.
//!
//! Модуль ничего не знает про сеть и устройства ввода: его можно гонять
//! в тестах на синтетическом сигнале, что и делается в CI.

pub mod chain;
pub mod denoise;
pub mod resample;
pub mod vad;

/// Частота, на которой работает голос в Discord.
pub const SAMPLE_RATE: u32 = 48_000;

/// Длина кадра Opus/RTP: 10 мс.
pub const FRAME_SIZE: usize = 480;

#[cfg(test)]
pub(crate) mod test_signal;

pub use chain::VoiceChain;
pub use denoise::NoiseSuppressor;
pub use resample::LinearResampler;
pub use vad::Vad;
