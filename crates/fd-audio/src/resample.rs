//! Ресемплинг: устройства дают 44.1, 32 или 16 кГц, а Opus и RNNoise хотят 48.
//!
//! Линейная интерполяция — не аудиофильский вариант, но для голоса в 48 кГц
//! этого достаточно: артефакты уходят в ультразвук, а CPU-бюджет остаётся
//! копеечным. Если понадобится качество — заменим на `rubato` не меняя API.

pub struct LinearResampler {
    from: u32,
    to: u32,
    position: f64,
}

impl LinearResampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            from,
            to,
            position: 0.0,
        }
    }

    pub fn is_passthrough(&self) -> bool {
        self.from == self.to
    }

    /// Обрабатывает очередной кусок, продолжая с того места, где остановился.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.is_passthrough() || input.is_empty() {
            return input.to_vec();
        }

        let ratio = self.from as f64 / self.to as f64;
        let mut output = Vec::with_capacity((input.len() as f64 / ratio) as usize + 2);

        while self.position < input.len() as f64 {
            let index = self.position.floor() as usize;
            let fraction = (self.position - index as f64) as f32;
            let left = input[index.min(input.len() - 1)];
            let right = input.get(index + 1).copied().unwrap_or(left);
            output.push(left + (right - left) * fraction);
            self.position += ratio;
        }

        self.position -= input.len() as f64;
        if self.position < 0.0 {
            self.position = 0.0;
        }

        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal;

    #[test]
    fn passthrough_is_lossless() {
        let mut resampler = LinearResampler::new(48_000, 48_000);
        let input = vec![0.1, -0.2, 0.3];
        assert_eq!(resampler.process(&input), input);
    }

    #[test]
    fn upsamples_44k_to_48k() {
        let mut resampler = LinearResampler::new(44_100, 48_000);
        let mut phase = 0.0;
        let mut input = vec![0.0; 4410];
        test_signal::tone(440.0, 44_100, &mut phase, &mut input);

        let output = resampler.process(&input);
        let expected = 4410.0 * 48_000.0 / 44_100.0;
        assert!(
            (output.len() as f32 - expected).abs() <= 2.0,
            "ожидали ~{expected}, получили {}",
            output.len()
        );
        assert!(output.iter().all(|sample| sample.abs() <= 0.6));
    }

    #[test]
    fn keeps_position_between_chunks() {
        let mut resampler = LinearResampler::new(44_100, 48_000);
        let chunk = vec![0.5f32; 441];

        let first = resampler.process(&chunk).len();
        let second = resampler.process(&chunk).len();

        // Два одинаковых куска должны дать одинаковое число сэмплов (плюс-минус 1).
        assert!((first as i32 - second as i32).abs() <= 1, "{first} vs {second}");
    }
}
