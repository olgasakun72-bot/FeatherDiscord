//! IP discovery — первый UDP-пакет голосового соединения.
//!
//! Клиент отправляет 74 байта, сервер отвечает теми же 74 байтами, но с
//! внешним адресом и портом клиента. Без этого шага нельзя отправить
//! SELECT_PROTOCOL, а значит и говорить.
//!
//! Формат проверен по рабочей реализации (Abaddon, `voiceclient.cpp`):
//! запрос — `00 01`, длина 70 (BE), ssrc (BE), 66 нулей;
//! ответ — `00 02`, длина 70 (BE), ssrc (BE), адрес ASCII до нуля, порт (BE).

pub const PACKET_LEN: usize = 74;

/// Запрос на 74 байта.
pub fn request(ssrc: u32) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[0] = 0x00;
    packet[1] = 0x01;
    packet[2..4].copy_from_slice(&70u16.to_be_bytes());
    packet[4..8].copy_from_slice(&ssrc.to_be_bytes());
    packet
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct External {
    pub address: String,
    pub port: u16,
}

/// Разбирает ответ. `None` — это не ответ на discovery (например, чужой RTP).
pub fn parse_response(buf: &[u8]) -> Option<External> {
    if buf.len() < PACKET_LEN || buf[0] != 0x00 || buf[1] != 0x02 {
        return None;
    }

    let raw = &buf[8..72];
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    let address = String::from_utf8_lossy(&raw[..end]).trim().to_string();
    if address.is_empty() {
        return None;
    }

    Some(External {
        address,
        port: u16::from_be_bytes([buf[72], buf[73]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_has_expected_header() {
        let packet = request(0xDEAD_BEEF);
        assert_eq!(packet.len(), 74);
        assert_eq!(&packet[..4], &[0x00, 0x01, 0x00, 0x46]);
        assert_eq!(&packet[4..8], &[0xDE, 0xAD, 0xBE, 0xEF]);
        assert!(packet[8..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn parses_ipv4_response() {
        let mut buf = [0u8; 74];
        buf[0] = 0x00;
        buf[1] = 0x02;
        buf[2..4].copy_from_slice(&70u16.to_be_bytes());
        buf[4..8].copy_from_slice(&0xDEAD_BEEFu32.to_be_bytes());
        buf[8..19].copy_from_slice(b"203.0.113.9");
        buf[72..74].copy_from_slice(&50001u16.to_be_bytes());

        let parsed = parse_response(&buf).expect("ответ должен разбираться");
        assert_eq!(parsed.address, "203.0.113.9");
        assert_eq!(parsed.port, 50001);
    }

    #[test]
    fn rejects_foreign_packets() {
        assert!(parse_response(&[0u8; 74]).is_none());
        assert!(parse_response(&[0x00, 0x02, 0x00]).is_none());
        assert!(parse_response(&[]).is_none());
    }
}
