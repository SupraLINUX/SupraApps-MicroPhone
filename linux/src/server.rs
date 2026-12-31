//! Servidor de control (TCP) y audio (UDP/TCP) del lado Linux.

use std::fs::File;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::audio::AudioCmd;
use crate::protocol::*;
use crate::state::{lock, ClientInfo, SharedState};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Udp,
    Tcp,
}

struct ActiveSession {
    session: u32,
    peer_ip: IpAddr,
    /// Puerto UDP declarado por el cliente en el hello (0 = cualquiera).
    peer_udp_port: u16,
    transport: Transport,
    stop: AtomicBool,
    tcp: Mutex<TcpStream>,
}

struct ServerInner {
    state: SharedState,
    audio_tx: Sender<AudioCmd>,
    active: Mutex<Option<Arc<ActiveSession>>>,
    udp_port: u16,
    shutdown: AtomicBool,
}

impl ServerInner {
    /// Desconecta al cliente activo (si hay) de forma ordenada.
    fn disconnect(&self) {
        let active = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        let Some(active) = active else { return };
        active.stop.store(true, Ordering::Release);
        {
            let mut s = active.tcp.lock().unwrap_or_else(|e| e.into_inner());
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = send_line(
                &mut *s,
                &json!({"type": "bye", "reason": "Desconectado desde MicroPhone"}),
            );
            let _ = s.shutdown(Shutdown::Both);
        }
        {
            let mut st = lock(&self.state);
            if st.client.as_ref().map(|c| c.session) == Some(active.session) {
                st.client = None;
            }
        }
        let _ = self.audio_tx.send(AudioCmd::SessionEnded {
            session: active.session,
        });
    }
}

pub struct Server {
    inner: Arc<ServerInner>,
}

impl Server {
    pub fn start(
        port: u16,
        state: SharedState,
        audio_tx: Sender<AudioCmd>,
    ) -> Result<Self, String> {
        let tcp = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("No se pudo abrir el puerto TCP {port}: {e}"))?;
        let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("No se pudo abrir el puerto UDP {port}: {e}"))?;
        tcp.set_nonblocking(true)
            .map_err(|e| format!("TCP set_nonblocking: {e}"))?;
        udp.set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| format!("UDP set_read_timeout: {e}"))?;

        let inner = Arc::new(ServerInner {
            state: state.clone(),
            audio_tx,
            active: Mutex::new(None),
            udp_port: port,
            shutdown: AtomicBool::new(false),
        });

        {
            let inner = inner.clone();
            thread::Builder::new()
                .name("microphone-udp".into())
                .spawn(move || udp_loop(inner, udp))
                .map_err(|e| format!("hilo UDP: {e}"))?;
        }
        {
            let inner = inner.clone();
            thread::Builder::new()
                .name("microphone-tcp".into())
                .spawn(move || tcp_loop(inner, tcp))
                .map_err(|e| format!("hilo TCP: {e}"))?;
        }

        {
            let mut st = lock(&state);
            st.server_error = None;
        }
        Ok(Self { inner })
    }

    pub fn disconnect_client(&self) {
        self.inner.disconnect();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.inner.shutdown.store(true, Ordering::Release);
        self.inner.disconnect();
    }
}

fn tcp_loop(inner: Arc<ServerInner>, listener: TcpListener) {
    loop {
        if inner.shutdown.load(Ordering::Relaxed) {
            break;
        }
        match listener.accept() {
            Ok((stream, addr)) => {
                let _ = stream.set_nonblocking(false);
                let inner2 = inner.clone();
                let _ = thread::Builder::new()
                    .name("microphone-conn".into())
                    .spawn(move || handle_connection(inner2, stream, addr));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                eprintln!("[microphone] error de accept: {e}");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn udp_loop(inner: Arc<ServerInner>, socket: UdpSocket) {
    let mut buf = [0u8; 2048];
    loop {
        if inner.shutdown.load(Ordering::Relaxed) {
            break;
        }
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                if n != PACKET_BYTES {
                    ignored(&inner);
                    continue;
                }
                let Some(pkt) = AudioPacket::parse(&buf[..n]) else {
                    ignored(&inner);
                    continue;
                };
                let active = {
                    let guard = inner.active.lock().unwrap_or_else(|e| e.into_inner());
                    guard.clone()
                };
                let Some(active) = active else {
                    ignored(&inner);
                    continue;
                };
                let port_ok =
                    active.peer_udp_port == 0 || active.peer_udp_port == from.port();
                if active.transport != Transport::Udp
                    || active.session != pkt.session
                    || active.peer_ip != from.ip()
                    || !port_ok
                {
                    ignored(&inner);
                    continue;
                }
                mark_audio(&inner, active.session);
                let samples = samples_from_payload(pkt.payload);
                let _ = inner.audio_tx.send(AudioCmd::Packet {
                    session: active.session,
                    seq: pkt.seq,
                    samples,
                });
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(e) => {
                eprintln!("[microphone] error UDP: {e}");
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn ignored(inner: &Arc<ServerInner>) {
    let mut st = lock(&inner.state);
    st.audio.packets_ignored += 1;
}

fn mark_audio(inner: &Arc<ServerInner>, session_id: u32) {
    let mut st = lock(&inner.state);
    if let Some(c) = st.client.as_mut() {
        if c.session == session_id {
            c.last_audio = Some(Instant::now());
        }
    }
}

fn handle_connection(inner: Arc<ServerInner>, mut stream: TcpStream, addr: SocketAddr) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let read_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(read_stream);

    let line = match read_line_limited(&mut reader, 4096) {
        Ok(Some(l)) => l,
        _ => return,
    };
    let hello: Hello = match serde_json::from_str(&line) {
        Ok(h) => h,
        Err(e) => {
            let _ = send_line(
                &mut stream,
                &json!({"type": "error", "reason": format!("Handshake inválido: {e}")}),
            );
            return;
        }
    };
    if let Err(reason) = hello.validate() {
        let _ = send_line(&mut stream, &json!({"type": "error", "reason": reason}));
        return;
    }

    let is_udp = hello.transport == "udp";
    let session_id = random_session_id();
    let device: String = {
        let d = hello.device.trim();
        if d.is_empty() {
            "Android".to_string()
        } else {
            d.chars().take(64).collect()
        }
    };

    let tcp_clone = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let active = Arc::new(ActiveSession {
        session: session_id,
        peer_ip: addr.ip(),
        peer_udp_port: if is_udp { hello.udp_port } else { 0 },
        transport: if is_udp { Transport::Udp } else { Transport::Tcp },
        stop: AtomicBool::new(false),
        tcp: Mutex::new(tcp_clone),
    });

    {
        let mut guard = inner.active.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            drop(guard);
            let _ = send_line(
                &mut stream,
                &json!({"type": "busy", "reason": "Ya hay un dispositivo conectado"}),
            );
            return;
        }
        *guard = Some(active.clone());
    }

    let welcome = json!({
        "type": "welcome",
        "version": PROTOCOL_VERSION,
        "session": session_id,
        "udp_port": inner.udp_port,
        "frame_ms": FRAME_MS
    });
    if send_line(&mut stream, &welcome).is_err() {
        finish_session(&inner, &active);
        return;
    }

    {
        let mut st = lock(&inner.state);
        st.client = Some(ClientInfo {
            device: device.clone(),
            addr: addr.to_string(),
            transport: hello.transport.clone(),
            session: session_id,
            connected_at: Instant::now(),
            last_audio: None,
        });
    }
    let _ = inner
        .audio_tx
        .send(AudioCmd::SessionStarted { session: session_id });
    eprintln!(
        "[microphone] conectado: {device} desde {addr} (transporte {})",
        hello.transport
    );

    if is_udp {
        // Control por líneas JSON: ping/pong. El audio llega por UDP.
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        loop {
            if active.stop.load(Ordering::Relaxed) || inner.shutdown.load(Ordering::Relaxed) {
                break;
            }
            match read_line_limited(&mut reader, 2048) {
                Ok(Some(line)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if v.get("type").and_then(|t| t.as_str()) == Some("ping") {
                            let mut s = active.tcp.lock().unwrap_or_else(|e| e.into_inner());
                            let _ = send_line(&mut *s, &json!({"type": "pong"}));
                        }
                    }
                }
                Ok(None) => break, // el cliente cerró
                Err(e)
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }
    } else {
        // Audio por TCP: [len u32 LE][paquete de 972 bytes]...
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        loop {
            if active.stop.load(Ordering::Relaxed) || inner.shutdown.load(Ordering::Relaxed) {
                break;
            }
            let mut len_buf = [0u8; 4];
            match reader.read_exact(&mut len_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
            let len = u32::from_le_bytes(len_buf) as usize;
            if len != PACKET_BYTES {
                break;
            }
            let mut pkt_buf = vec![0u8; PACKET_BYTES];
            match reader.read_exact(&mut pkt_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
            if let Some(pkt) = AudioPacket::parse(&pkt_buf) {
                if pkt.session != session_id {
                    continue;
                }
                mark_audio(&inner, session_id);
                let samples = samples_from_payload(pkt.payload);
                let _ = inner.audio_tx.send(AudioCmd::Packet {
                    session: session_id,
                    seq: pkt.seq,
                    samples,
                });
            }
        }
    }

    finish_session(&inner, &active);
}

fn finish_session(inner: &Arc<ServerInner>, active: &Arc<ActiveSession>) {
    {
        let mut guard = inner.active.lock().unwrap_or_else(|e| e.into_inner());
        let is_same = guard
            .as_ref()
            .map(|a| Arc::ptr_eq(a, active))
            .unwrap_or(false);
        if is_same {
            *guard = None;
        }
    }
    {
        let mut st = lock(&inner.state);
        if st.client.as_ref().map(|c| c.session) == Some(active.session) {
            st.client = None;
            st.audio = Default::default();
        }
    }
    let _ = inner.audio_tx.send(AudioCmd::SessionEnded {
        session: active.session,
    });
    eprintln!("[microphone] sesión {} finalizada", active.session);
}

fn send_line(stream: &mut TcpStream, value: &Value) -> io::Result<()> {
    let mut line = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()
}

/// Lee una línea UTF-8 de como máximo `limit` bytes (incluyendo el '\n').
fn read_line_limited<R: BufRead>(reader: &mut R, limit: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = reader.by_ref().take(limit as u64).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if !buf.ends_with(b"\n") {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "línea demasiado larga",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "UTF-8 inválido"))
}

fn random_session_id() -> u32 {
    let mut b = [0u8; 4];
    if let Ok(mut f) = File::open("/dev/urandom") {
        if f.read_exact(&mut b).is_ok() {
            let v = u32::from_le_bytes(b);
            if v != 0 {
                return v;
            }
        }
    }
    let v = (std::process::id().wrapping_mul(2654435761) ^ 0x9E37_79B9) | 1;
    v
}
