//! Hilo de audio: recibe paquetes de la sesión activa, los ordena en el buffer de
//! jitter, aplica ganancia/mute y los escribe al FIFO del micrófono virtual a
//! ritmo real (un frame de 10 ms cada 10 ms).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::jitter::{JitterBuffer, Pop};
use crate::protocol::{FRAME_MS, FRAME_SAMPLES, PAYLOAD_BYTES};
use crate::state::{lock, AudioStats, SharedState};
use crate::virtual_mic::FifoWriter;

pub enum AudioCmd {
    SessionStarted { session: u32 },
    Packet { session: u32, seq: u32, samples: Vec<i16> },
    SessionEnded { session: u32 },
    Shutdown,
}

const TICK: Duration = Duration::from_millis(FRAME_MS as u64);

pub fn spawn_audio_thread(
    state: SharedState,
    rx: Receiver<AudioCmd>,
    fifo_path: PathBuf,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("microphone-audio".into())
        .spawn(move || audio_loop(state, rx, fifo_path))
        .expect("no se pudo crear el hilo de audio")
}

fn audio_loop(state: SharedState, rx: Receiver<AudioCmd>, fifo_path: PathBuf) {
    let mut jb = JitterBuffer::new();
    let mut writer = FifoWriter::new(fifo_path);
    let mut session: Option<u32> = None;
    let mut next_tick = Instant::now();
    let mut rms_smooth: f32 = 0.0;
    let mut peak_hold: f32 = 0.0;
    let mut peak_hold_until = Instant::now();

    loop {
        let now = Instant::now();
        if jb.running() && now >= next_tick {
            let mut out = [0u8; PAYLOAD_BYTES];
            let mut raw_peak: f32 = 0.0;
            match jb.pop(now) {
                Pop::Frame(samples) => {
                    smooth_rms(&mut rms_smooth, rms_of(&samples));
                    raw_peak = peak_of(&samples);
                    encode_with_gain(&state, &samples, &mut out);
                    writer.write_frame(&out);
                }
                Pop::Silence => {
                    smooth_rms(&mut rms_smooth, 0.0);
                    // out ya son ceros; el silencio se escribe igual para mantener el ritmo.
                    writer.write_frame(&out);
                }
                Pop::Idle => {
                    smooth_rms(&mut rms_smooth, 0.0);
                }
            }
            // Peak hold: retiene el máximo ~900 ms y después decae suavemente.
            if raw_peak >= peak_hold {
                peak_hold = raw_peak;
                peak_hold_until = now + Duration::from_millis(900);
            } else if now >= peak_hold_until {
                peak_hold = (peak_hold - 0.008).max(raw_peak).max(0.0);
            }
            publish(&state, &jb, rms_smooth, peak_hold);
            next_tick += TICK;
            // Si nos atrasamos más de un tick (p.ej. el equipo se suspendió), resincronizamos.
            let now2 = Instant::now();
            if next_tick + TICK < now2 {
                next_tick = now2 + TICK;
            }
            continue;
        }

        let timeout = if jb.running() {
            next_tick
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(20))
        } else {
            Duration::from_millis(100)
        };

        match rx.recv_timeout(timeout) {
            Ok(AudioCmd::SessionStarted { session: s }) => {
                session = Some(s);
                jb.reset();
                jb.reset_stats();
                rms_smooth = 0.0;
                peak_hold = 0.0;
                peak_hold_until = Instant::now();
                publish(&state, &jb, 0.0, 0.0);
            }
            Ok(AudioCmd::Packet { session: s, seq, samples }) => {
                if session == Some(s) && samples.len() == FRAME_SAMPLES {
                    let now = Instant::now();
                    jb.push(seq, samples, now);
                    if !jb.running() && jb.maybe_start(now) {
                        next_tick = Instant::now();
                    }
                }
            }
            Ok(AudioCmd::SessionEnded { session: s }) => {
                if session == Some(s) {
                    session = None;
                    jb.reset();
                    rms_smooth = 0.0;
                    let mut st = lock(&state);
                    st.audio = AudioStats::default();
                }
            }
            Ok(AudioCmd::Shutdown) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn rms_of(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .map(|&s| {
            let v = s as f64 / 32768.0;
            v * v
        })
        .sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn peak_of(samples: &[i16]) -> f32 {
    samples
        .iter()
        .map(|&s| (s as f32).abs() / 32768.0)
        .fold(0.0f32, f32::max)
        .min(1.0)
}

fn smooth_rms(prev: &mut f32, raw: f32) {
    // Ataque rápido, caída suave: se siente como un vúmetro.
    *prev = if raw > *prev {
        *prev * 0.4 + raw * 0.6
    } else {
        *prev * 0.85 + raw * 0.15
    };
}

fn encode_with_gain(state: &SharedState, samples: &[i16], out: &mut [u8]) {
    let (gain, muted) = {
        let st = lock(state);
        (st.gain, st.muted)
    };
    let g = if muted { 0.0 } else { gain };
    if (g - 1.0).abs() < 1e-4 {
        for (i, s) in samples.iter().enumerate() {
            out[i * 2..i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
    } else {
        for (i, s) in samples.iter().enumerate() {
            let v = ((*s as f32) * g).round().clamp(-32768.0, 32767.0) as i16;
            out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
}

fn publish(state: &SharedState, jb: &JitterBuffer, rms: f32, peak: f32) {
    let mut st = lock(state);
    st.audio.rms = rms;
    st.audio.peak = peak;
    st.audio.received = jb.stats.received;
    st.audio.lost = jb.stats.lost;
    st.audio.dropped = jb.stats.dropped;
    st.audio.underruns = jb.stats.underruns;
    st.audio.buffer_ms = jb.buffered_ms();
}
