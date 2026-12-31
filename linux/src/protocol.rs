//! Constantes y helpers del protocolo MicroPhone v1 (ver `docs/protocol.md`).

use serde::Deserialize;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 47800;
pub const SAMPLE_RATE: u32 = 48000;
pub const CHANNELS: u16 = 1;
pub const FRAME_MS: u32 = 10;
pub const FRAME_SAMPLES: usize = 480;
pub const HEADER_BYTES: usize = 12;
pub const PAYLOAD_BYTES: usize = FRAME_SAMPLES * 2;
pub const PACKET_BYTES: usize = HEADER_BYTES + PAYLOAD_BYTES;
pub const SERVICE_TYPE: &str = "_microphone._tcp.local.";

#[derive(Debug, Clone, Deserialize)]
pub struct Hello {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub device: String,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default)]
    pub udp_port: u16,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u16,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub frame_ms: u32,
}

fn default_transport() -> String {
    "udp".to_string()
}

impl Hello {
    /// Valida los campos del handshake. Devuelve un mensaje de error legible si algo no coincide.
    pub fn validate(&self) -> Result<(), String> {
        if self.kind != "hello" {
            return Err("Se esperaba un mensaje «hello»".into());
        }
        if self.version != PROTOCOL_VERSION {
            return Err(format!(
                "Versión de protocolo no soportada: {} (se espera {})",
                self.version, PROTOCOL_VERSION
            ));
        }
        if self.transport != "udp" && self.transport != "tcp" {
            return Err(format!("Transporte desconocido: {}", self.transport));
        }
        if self.sample_rate != SAMPLE_RATE {
            return Err(format!(
                "Frecuencia de muestreo no soportada: {} (se espera {})",
                self.sample_rate, SAMPLE_RATE
            ));
        }
        if self.channels != CHANNELS {
            return Err(format!("Canales no soportados: {} (se espera 1)", self.channels));
        }
        if self.format != "s16le" {
            return Err(format!("Formato no soportado: {} (se espera s16le)", self.format));
        }
        if self.frame_ms != FRAME_MS {
            return Err(format!("Tamaño de frame no soportado: {} ms (se espera 10)", self.frame_ms));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct AudioPacket<'a> {
    pub session: u32,
    pub seq: u32,
    #[allow(dead_code)]
    pub timestamp_ms: u32,
    pub payload: &'a [u8],
}

impl<'a> AudioPacket<'a> {
    pub fn parse(buf: &'a [u8]) -> Option<Self> {
        if buf.len() != PACKET_BYTES {
            return None;
        }
        Some(Self {
            session: u32::from_le_bytes(buf[0..4].try_into().ok()?),
            seq: u32::from_le_bytes(buf[4..8].try_into().ok()?),
            timestamp_ms: u32::from_le_bytes(buf[8..12].try_into().ok()?),
            payload: &buf[12..],
        })
    }
}

/// Convierte el payload PCM s16le en muestras.
pub fn samples_from_payload(payload: &[u8]) -> Vec<i16> {
    payload
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_packet() {
        let mut buf = vec![0u8; PACKET_BYTES];
        buf[0..4].copy_from_slice(&7u32.to_le_bytes());
        buf[4..8].copy_from_slice(&42u32.to_le_bytes());
        buf[8..12].copy_from_slice(&1000u32.to_le_bytes());
        let pkt = AudioPacket::parse(&buf).unwrap();
        assert_eq!(pkt.session, 7);
        assert_eq!(pkt.seq, 42);
        assert_eq!(pkt.timestamp_ms, 1000);
        assert_eq!(samples_from_payload(pkt.payload).len(), FRAME_SAMPLES);
        assert!(AudioPacket::parse(&buf[..PACKET_BYTES - 1]).is_none());
    }

    #[test]
    fn hello_validation() {
        let h: Hello = serde_json::from_str(
            r#"{"type":"hello","version":1,"device":"x","transport":"udp","sample_rate":48000,"channels":1,"format":"s16le","frame_ms":10}"#,
        )
        .unwrap();
        assert!(h.validate().is_ok());
        let bad: Hello = serde_json::from_str(
            r#"{"type":"hello","version":2,"device":"x","transport":"udp","sample_rate":48000,"channels":1,"format":"s16le","frame_ms":10}"#,
        )
        .unwrap();
        assert!(bad.validate().is_err());
    }
}
