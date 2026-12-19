//! Генераторы сигналов для тестов: без внешних зависимостей и без файлов.

pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1))
    }

    /// Псевдослучайное число в `[-1, 1]`.
    pub fn next_f32(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let bits = (self.0 >> 40) as u32; // 24 бита
        (bits as f32 / 8_388_607.5) - 1.0
    }

    pub fn next_in(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.next_f32() + 1.0) * 0.5
    }
}

/// Белый шум заданной амплитуды.
pub fn white_noise(rng: &mut Lcg, buffer: &mut [f32], amplitude: f32) {
    for sample in buffer.iter_mut() {
        *sample = rng.next_f32() * amplitude;
    }
}

/// Средний квадрат — простая мера энергии, по ней и сравниваем.
pub fn energy(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32
}

/// Синус заданной частоты — для проверки ресемплера.
pub fn tone(frequency: f32, sample_rate: u32, phase: &mut f32, buffer: &mut [f32]) {
    let step = std::f32::consts::TAU * frequency / sample_rate as f32;
    for sample in buffer.iter_mut() {
        *sample = phase.sin() * 0.5;
        *phase += step;
        if *phase > std::f32::consts::TAU {
            *phase -= std::f32::consts::TAU;
        }
    }
}
