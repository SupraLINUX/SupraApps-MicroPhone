//! Buffer de jitter adaptativo para frames PCM de 10 ms.
//!
//! - Reordena por número de secuencia y espera un prebuffer de 3 frames (30 ms).
//! - Si la cola supera 8 frames descarta los más viejos para acotar la latencia.
//! - Los huecos se rellenan con frames de silencio y se contabilizan como perdidos.
//! - Tras 300 ms seguidos sin datos reinicia el buffer para resincronizar la secuencia.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::protocol::FRAME_MS;

const PREBUFFER_FRAMES: usize = 3;
const MAX_BUFFER_FRAMES: usize = 8;
const START_WAIT: Duration = Duration::from_millis(25);
const MAX_SILENCE_RUN: u32 = 30;

#[derive(Debug, Default, Clone)]
pub struct JitterStats {
    pub received: u64,
    pub lost: u64,
    pub dropped: u64,
    pub duplicates: u64,
    pub underruns: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pop {
    Frame(Vec<i16>),
    Silence,
    Idle,
}

pub struct JitterBuffer {
    /// Secuencia del primer paquete recibido; el resto se indexa relativo a ella
    /// (los paquetes que llegan antes de tiempo pueden quedar con índice negativo).
    base: Option<u32>,
    next: i64,
    map: BTreeMap<i64, Vec<i16>>,
    running: bool,
    first_queued_at: Option<Instant>,
    silence_run: u32,
    pub stats: JitterStats,
}

impl JitterBuffer {
    pub fn new() -> Self {
        Self {
            base: None,
            next: 0,
            map: BTreeMap::new(),
            running: false,
            first_queued_at: None,
            silence_run: 0,
            stats: JitterStats::default(),
        }
    }

    pub fn reset(&mut self) {
        self.base = None;
        self.next = 0;
        self.map.clear();
        self.running = false;
        self.first_queued_at = None;
        self.silence_run = 0;
    }

    pub fn reset_stats(&mut self) {
        self.stats = JitterStats::default();
    }

    pub fn running(&self) -> bool {
        self.running
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Milisegundos de audio encolados (para mostrar en la UI).
    pub fn buffered_ms(&self) -> u32 {
        if self.running {
            self.map.len() as u32 * FRAME_MS
        } else {
            0
        }
    }

    /// Inserta un frame recibido. `samples` debe tener `FRAME_SAMPLES` muestras.
    pub fn push(&mut self, seq: u32, samples: Vec<i16>, now: Instant) {
        if self.base.is_none() {
            self.base = Some(seq);
            self.next = 0;
        }
        let base = self.base.unwrap();
        // i32: diferencia módulo 2^32, válida mientras la sesión no supere 2^31 frames (~124 días).
        let delta = seq.wrapping_sub(base) as i32;
        let idx = delta as i64;
        if self.running && idx < self.next {
            self.stats.dropped += 1;
            return;
        }
        if self.map.contains_key(&idx) {
            self.stats.duplicates += 1;
            return;
        }
        self.map.insert(idx, samples);
        self.stats.received += 1;
        if self.first_queued_at.is_none() {
            self.first_queued_at = Some(now);
        }

        // Si nos pasamos del máximo, descartamos los frames más viejos para reducir latencia.
        while self.map.len() > MAX_BUFFER_FRAMES {
            if let Some((&oldest, _)) = self.map.iter().next() {
                self.map.remove(&oldest);
                if self.running {
                    self.next = self.next.max(oldest + 1);
                    self.silence_run = 0;
                }
                self.stats.dropped += 1;
            } else {
                break;
            }
        }
    }

    /// Decide si ya se puede empezar a reproducir (prebuffer completo o espera máxima).
    pub fn maybe_start(&mut self, now: Instant) -> bool {
        if self.running {
            return true;
        }
        if self.map.is_empty() {
            return false;
        }
        let waited = self
            .first_queued_at
            .map(|t| now.duration_since(t) >= START_WAIT)
            .unwrap_or(false);
        if self.map.len() >= PREBUFFER_FRAMES || waited {
            self.running = true;
            self.silence_run = 0;
            if let Some((&first, _)) = self.map.iter().next() {
                self.next = first;
            }
            return true;
        }
        false
    }

    /// Extrae el siguiente frame a reproducir (o silencio si falta / hay underrun).
    pub fn pop(&mut self, _now: Instant) -> Pop {
        if !self.running {
            return Pop::Idle;
        }
        if let Some(frame) = self.map.remove(&self.next) {
            self.next += 1;
            self.silence_run = 0;
            if self.map.is_empty() {
                self.first_queued_at = None;
            }
            return Pop::Frame(frame);
        }
        // No está el frame esperado: ¿hay frames más nuevos esperando?
        if let Some((&smallest, _)) = self.map.iter().next() {
            if smallest > self.next {
                self.next += 1;
                self.stats.lost += 1;
                self.silence_run += 1;
                return Pop::Silence;
            }
        }
        // No hay ningún dato: underrun.
        self.stats.underruns += 1;
        self.silence_run += 1;
        if self.silence_run >= MAX_SILENCE_RUN {
            self.reset();
            return Pop::Idle;
        }
        Pop::Silence
    }
}

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::FRAME_SAMPLES;

    fn frame(v: i16) -> Vec<i16> {
        vec![v; FRAME_SAMPLES]
    }

    #[test]
    fn prebuffer_and_order() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        jb.push(2, frame(2), now);
        jb.push(0, frame(0), now);
        assert!(!jb.maybe_start(now));
        jb.push(1, frame(1), now);
        assert!(jb.maybe_start(now));
        assert_eq!(jb.pop(now), Pop::Frame(frame(0)));
        assert_eq!(jb.pop(now), Pop::Frame(frame(1)));
        assert_eq!(jb.pop(now), Pop::Frame(frame(2)));
    }

    #[test]
    fn gap_is_silence_and_counted_lost() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        jb.push(0, frame(0), now);
        jb.push(1, frame(1), now);
        jb.push(2, frame(2), now);
        jb.maybe_start(now);
        jb.pop(now); // 0
        jb.pop(now); // 1
        jb.push(4, frame(4), now); // falta el 3
        assert_eq!(jb.pop(now), Pop::Frame(frame(2)));
        assert_eq!(jb.pop(now), Pop::Silence);
        assert_eq!(jb.stats.lost, 1);
        assert_eq!(jb.pop(now), Pop::Frame(frame(4)));
    }

    #[test]
    fn overflow_drops_oldest() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        for s in 0..3 {
            jb.push(s, frame(s as i16), now);
        }
        jb.maybe_start(now);
        // Llegan muchos de golpe ( ráfaga de red)
        for s in 3..20 {
            jb.push(s, frame(s as i16), now);
        }
        assert!(jb.len() <= MAX_BUFFER_FRAMES);
        assert!(jb.stats.dropped > 0);
        // Lo siguiente que suena debe ser el más viejo conservado, no el 0 descartado.
        let first = match jb.pop(now) {
            Pop::Frame(f) => f[0],
            other => panic!("esperaba frame, llegó {other:?}"),
        };
        assert!(first >= 11, "first={first}");
    }

    #[test]
    fn late_and_duplicate_packets_are_discarded() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        for s in 0..3 {
            jb.push(s, frame(s as i16), now);
        }
        jb.maybe_start(now);
        assert_eq!(jb.pop(now), Pop::Frame(frame(0)));
        jb.push(0, frame(0), now); // tarde
        jb.push(1, frame(1), now); // duplicado (1 ya estaba)
        assert_eq!(jb.stats.dropped, 1);
        assert_eq!(jb.stats.duplicates, 1);
    }

    #[test]
    fn long_underrun_resets() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        jb.push(0, frame(0), now);
        jb.push(1, frame(1), now);
        jb.push(2, frame(2), now);
        jb.maybe_start(now);
        for _ in 0..3 {
            assert!(matches!(jb.pop(now), Pop::Frame(_)));
        }
        let mut idles = 0;
        for _ in 0..MAX_SILENCE_RUN + 2 {
            match jb.pop(now) {
                Pop::Silence => {}
                Pop::Idle => idles += 1,
                Pop::Frame(_) => panic!("no debería haber frames"),
            }
        }
        assert!(idles >= 1);
        assert!(!jb.running());
        // Nueva secuencia tras el reset (p.ej. 100) debe arrancar de cero sin silencios masivos.
        jb.push(100, frame(1), now);
        jb.push(101, frame(2), now);
        jb.push(102, frame(3), now);
        assert!(jb.maybe_start(now));
        assert_eq!(jb.pop(now), Pop::Frame(frame(1)));
    }

    #[test]
    fn sequence_wraparound() {
        let mut jb = JitterBuffer::new();
        let now = Instant::now();
        let base = u32::MAX - 1;
        jb.push(base, frame(1), now);
        jb.push(base.wrapping_add(1), frame(2), now);
        jb.push(base.wrapping_add(2), frame(3), now);
        assert!(jb.maybe_start(now));
        assert_eq!(jb.pop(now), Pop::Frame(frame(1)));
        assert_eq!(jb.pop(now), Pop::Frame(frame(2)));
        assert_eq!(jb.pop(now), Pop::Frame(frame(3)));
    }
}
