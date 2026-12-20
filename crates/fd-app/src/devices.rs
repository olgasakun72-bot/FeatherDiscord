//! Устройства ввода для шага настройки.
//!
//! Список нужен только чтобы человек увидел, что клиент нашёл микрофон. Сама
//! работа с устройствами живёт в `fd-audio` и `fd-noise-monitor`.

use cpal::traits::{DeviceTrait, HostTrait};

/// Имена микрофонов, которые видит система. Пустой список — не ошибка:
/// на сервере без звука клиент всё равно должен запуститься.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };

    devices
        .filter_map(|device| device.description().ok())
        .map(|description| description.name().to_string())
        .collect()
}
