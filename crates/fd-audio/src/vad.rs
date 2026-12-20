//! Детектор речи.
//!
//! Считаем не «настоящий» VAD, а гистерезис: RNNoise уже даёт вероятность речи,
//! остаётся не дёргаться на каждом кадре. Нужен для двух вещей — не отправлять
//! тишину в канал и не включать микрофон, когда никто не говорит.

pub const DEFAULT_PROBABILITY: f32 = 0.5;
pub const DEFAULT_RMS: f32 = 0.004;
pub const DEFAULT_HANGOVER_FRAMES: u32 = 30; // 300 мс при кадре 10 мс

#[derive(Debug, Clone, Copy)]
pub struct VadParams {
    pub probability_threshold: f32,
    pub rms_threshold: f32,
    pub hangover_frames: u32,
}

impl Default for VadParams {
    fn default() -> Self {
        Self {
            probability_threshold: DEFAULT_PROBABILITY,
            rms_threshold: DEFAULT_RMS,
            hangover_frames: DEFAULT_HANGOVER_FRAMES,
        }
    }
}

pub struct Vad {
    params: VadParams,
    hangover: u32,
    open: bool,
}

impl Vad {
    pub fn new() -> Self {
        Self::with_params(VadParams::default())
    }

    pub fn with_params(params: VadParams) -> Self {
        Self {
            params,
            hangover: 0,
            open: false,
        }
    }

    /// Обновляет состояние кадром и говорит, считается ли речь активной.
    pub fn update(&mut self, probability: f32, rms: f32) -> bool {
        let speech = probability >= self.params.probability_threshold && rms >= self.params.rms_threshold;

        if speech {
            self.hangover = self.params.hangover_frames;
            self.open = true;
        } else if self.hangover > 0 {
            self.hangover -= 1;
        } else {
            self.open = false;
        }

        self.open
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Default for Vad {
    fn default() -> Self {
        Self::new()
    }
}

/// Среднеквадратичное значение кадра.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal;

    #[test]
    fn opens_on_speech_and_stays_open_through_hangover() {
        let mut vad = Vad::new();

        assert!(vad.update(0.9, 0.05));
        // Речь кончилась, но гистерезис держит канал открытым.
        assert!(vad.update(0.0, 0.0));
        assert!(vad.is_open());
    }

    #[test]
    fn closes_after_hangover() {
        let mut vad = Vad::with_params(VadParams {
            hangover_frames: 3,
            ..VadParams::default()
        });

        assert!(vad.update(0.9, 0.05));
        for _ in 0..3 {
            assert!(vad.update(0.0, 0.0));
        }
        assert!(!vad.update(0.0, 0.0));
    }

    #[test]
    fn quiet_speech_probability_is_not_enough() {
        let mut vad = Vad::new();
        // RNNoise может ошибиться, но тишина по амплитуде закрывает канал.
        assert!(!vad.update(0.99, 0.0001));
    }

    #[test]
    fn rms_of_known_signal() {
        let mut rng = test_signal::Lcg::new(3);
        let buffer: Vec<f32> = (0..480).map(|_| rng.next_f32() * 0.5).collect();
        let value = rms(&buffer);
        assert!(value > 0.1 && value < 0.5, "неожиданный RMS {value}");
    }
}
