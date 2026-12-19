//! Цепочка обработки микрофона: кадры → шумодав → VAD → усиление.
//!
//! Именно этот тип будет вызывать голосовой путь (V3) перед Opus-кодированием.
//! Пока он же используется монитором `fd-noise-monitor`, чтобы шумодав можно
//! было услышать без Discord.

use crate::denoise::NoiseSuppressor;
use crate::vad::{rms, Vad, VadParams};

pub struct VoiceChain {
    suppressor: NoiseSuppressor,
    vad: Vad,
    gain: f32,
    suppress: bool,
    frames: u64,
    speech_frames: u64,
}

impl VoiceChain {
    pub fn new() -> Self {
        Self::with_options(true, 1.0, VadParams::default())
    }

    pub fn with_options(suppress: bool, gain: f32, vad_params: VadParams) -> Self {
        Self {
            suppressor: NoiseSuppressor::new(),
            vad: Vad::with_params(vad_params),
            gain: gain.max(0.0),
            suppress,
            frames: 0,
            speech_frames: 0,
        }
    }

    /// Обрабатывает кадр 480 сэмплов (10 мс). Возвращает признак «сейчас речь».
    pub fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> bool {
        let probability = if self.suppress {
            self.suppressor.process_frame(input, output)
        } else {
            output.copy_from_slice(input);
            1.0
        };

        if (self.gain - 1.0).abs() > f32::EPSILON {
            for sample in output.iter_mut() {
                *sample = (*sample * self.gain).clamp(-1.0, 1.0);
            }
        }

        let speech = self.vad.update(probability, rms(output));
        self.frames += 1;
        if speech {
            self.speech_frames += 1;
        }
        speech
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Доля кадров с речью — то, что в Discord показывает зелёное кольцо.
    pub fn speech_ratio(&self) -> f32 {
        if self.frames == 0 {
            return 0.0;
        }
        self.speech_frames as f32 / self.frames as f32
    }
}

impl Default for VoiceChain {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal;
    use std::time::Instant;

    #[test]
    fn passthrough_when_suppression_is_off() {
        let mut chain = VoiceChain::with_options(false, 1.0, VadParams::default());
        let input: Vec<f32> = (0..480).map(|index| (index as f32 / 480.0) - 0.5).collect();
        let mut output = vec![0.0; 480];

        chain.process_frame(&input, &mut output);
        assert_eq!(input, output);
    }

    #[test]
    fn gain_is_applied_and_clamped() {
        let mut chain = VoiceChain::with_options(false, 4.0, VadParams::default());
        let input = vec![0.5f32; 480];
        let mut output = vec![0.0; 480];

        chain.process_frame(&input, &mut output);
        assert!(output.iter().all(|sample| (sample - 1.0).abs() < 1e-6));
    }

    #[test]
    fn speech_ratio_is_zero_for_silence() {
        let mut chain = VoiceChain::new();
        let input = vec![0.0f32; 480];
        let mut output = vec![0.0; 480];

        for _ in 0..50 {
            chain.process_frame(&input, &mut output);
        }

        assert_eq!(chain.frames(), 50);
        assert!(chain.speech_ratio() < 0.1, "{}", chain.speech_ratio());
    }

    #[test]
    fn denoise_is_fast_enough_for_realtime() {
        // 10 секунд звука должны обрабатываться заметно быстрее, чем за 10 секунд,
        // иначе в голосовом канале будут щелчки и отставание.
        //
        // Бюджет проверяется только в release: в debug RNNoise в десятки раз
        // медленнее, и тест мерил бы скорость сборки, а не скорость кода.
        if cfg!(debug_assertions) {
            return;
        }

        let mut chain = VoiceChain::new();
        let mut rng = test_signal::Lcg::new(99);
        let mut input = vec![0.0f32; 480];
        let mut output = vec![0.0f32; 480];

        let started = Instant::now();
        for _ in 0..1000 {
            test_signal::white_noise(&mut rng, &mut input, 0.1);
            chain.process_frame(&input, &mut output);
        }
        let elapsed = started.elapsed();

        assert!(
            elapsed.as_secs_f32() < 2.0,
            "10 с звука обрабатывались {elapsed:?} — это слишком медленно для реального времени"
        );
    }
}
