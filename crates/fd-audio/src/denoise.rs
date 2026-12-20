//! Шумоподавление: RNNoise (порт `nnnoiseless`).
//!
//! Важная деталь: RNNoise обучен на 16-битном PCM, поэтому на вход ему нужны
//! f32 в диапазоне `[-32768, 32767]`, а не `[-1, 1]`. Обёртка делает
//! масштабирование сама — снаружи конвейер работает в обычных нормализованных
//! сэмплах.

use nnnoiseless::DenoiseState;

/// Кадр RNNoise: 10 мс при 48 кГц.
pub const FRAME_SIZE: usize = 480;
const SCALE: f32 = 32_768.0;

pub struct NoiseSuppressor {
    state: Box<DenoiseState<'static>>,
    input: Vec<f32>,
    output: Vec<f32>,
    primed: bool,
}

impl NoiseSuppressor {
    pub fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            input: vec![0.0; FRAME_SIZE],
            output: vec![0.0; FRAME_SIZE],
            primed: false,
        }
    }

    /// Обрабатывает ровно один кадр. Возвращает вероятность речи 0..1.
    ///
    /// Вход и выход — нормализованные сэмплы (`[-1, 1]`). Первый кадр
    /// отдаётся тишиной: у RNNoise он содержит артефакты разгона.
    pub fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> f32 {
        debug_assert_eq!(input.len(), FRAME_SIZE, "кадр должен быть 480 сэмплов");
        debug_assert_eq!(output.len(), FRAME_SIZE, "кадр должен быть 480 сэмплов");

        for (dst, src) in self.input.iter_mut().zip(input.iter().copied()) {
            *dst = src.clamp(-1.0, 1.0) * SCALE;
        }

        let probability = self.state.process_frame(&mut self.output, &self.input);

        if !self.primed {
            self.primed = true;
            output.fill(0.0);
            return probability;
        }

        // Клампим: RNNoise на синтезе может чуть выйти за диапазон, а Opus
        // и микшер ожидают нормализованный сигнал.
        for (dst, src) in output.iter_mut().zip(self.output.iter().copied()) {
            *dst = (src / SCALE).clamp(-1.0, 1.0);
        }

        probability
    }
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal;

    #[test]
    fn reduces_pure_noise() {
        let mut suppressor = NoiseSuppressor::new();
        let mut input = vec![0.0f32; FRAME_SIZE];
        let mut output = vec![0.0f32; FRAME_SIZE];
        let mut rng = test_signal::Lcg::new(7);

        let mut input_energy = 0.0;
        let mut output_energy = 0.0;

        // 100 кадров = 1 секунда. Первые 20 не считаем: RNNoise «прогревается».
        for frame in 0..100 {
            test_signal::white_noise(&mut rng, &mut input, 0.05);
            suppressor.process_frame(&input, &mut output);

            if frame >= 20 {
                input_energy += test_signal::energy(&input);
                output_energy += test_signal::energy(&output);
            }
        }

        assert!(
            output_energy < input_energy * 0.5,
            "шум должен давиться хотя бы вдвое: вход {input_energy:.6}, выход {output_energy:.6}"
        );
    }

    #[test]
    fn first_frame_is_silent() {
        let mut suppressor = NoiseSuppressor::new();
        let input = vec![0.3f32; FRAME_SIZE];
        let mut output = vec![1.0f32; FRAME_SIZE];

        suppressor.process_frame(&input, &mut output);

        assert!(output.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn keeps_output_in_range() {
        let mut suppressor = NoiseSuppressor::new();
        let mut rng = test_signal::Lcg::new(11);
        let mut input = vec![0.0f32; FRAME_SIZE];
        let mut output = vec![0.0f32; FRAME_SIZE];

        for _ in 0..20 {
            test_signal::white_noise(&mut rng, &mut input, 0.9);
            suppressor.process_frame(&input, &mut output);
            assert!(output.iter().all(|sample| sample.abs() <= 1.0));
        }
    }
}
