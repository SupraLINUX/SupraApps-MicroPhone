#!/usr/bin/env python3
"""Emisor de prueba del protocolo MicroPhone v1.

Sirve para probar la app de Linux (y el micrófono virtual) sin necesidad del teléfono.
Genera un tono (o reproduce un WAV) y lo envía como si fuera la app Android.

Ejemplos:
    scripts/test_sender.py --tone 440 --duration 3
    scripts/test_sender.py --transport tcp --tone 440 --duration 3
    scripts/test_sender.py --wav muestra.wav --duration 5
"""

import argparse
import json
import math
import socket
import struct
import sys
import threading
import time
import wave

FRAME_SAMPLES = 480
RATE = 48000
FRAME_MS = 10
HEADER = struct.Struct("<III")  # session, seq, timestamp_ms


def load_wav(path):
    with wave.open(path, "rb") as w:
        if w.getnchannels() != 1 or w.getframerate() != RATE or w.getsampwidth() != 2:
            raise SystemExit(f"{path}: se espera WAV PCM 16-bit mono 48 kHz")
        raw = w.readframes(w.getnframes())
    return struct.unpack("<%dh" % (len(raw) // 2), raw)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=47800)
    ap.add_argument("--transport", choices=["udp", "tcp"], default="udp")
    ap.add_argument("--device", default="Emisor de prueba")
    ap.add_argument("--tone", type=float, default=440.0, help="frecuencia del tono (Hz)")
    ap.add_argument("--amp", type=float, default=0.35, help="amplitud del tono (0..1)")
    ap.add_argument("--wav", help="WAV PCM s16le mono 48 kHz a enviar en loop")
    ap.add_argument("--duration", type=float, default=3.0, help="segundos a transmitir")
    ap.add_argument("--drop", type=float, default=0.0, help="fracción de paquetes a descartar (prueba de pérdidas)")
    args = ap.parse_args()

    samples_src = load_wav(args.wav) if args.wav else None
    total_samples = len(samples_src) if samples_src else None

    tcp = socket.create_connection((args.host, args.port), timeout=5)
    tcp.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    udp = None
    if args.transport == "udp":
        udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        udp.bind(("0.0.0.0", 0))
        udp_port = udp.getsockname()[1]
    else:
        udp_port = 0

    hello = {
        "type": "hello",
        "version": 1,
        "device": args.device,
        "transport": args.transport,
        "udp_port": udp_port,
        "sample_rate": RATE,
        "channels": 1,
        "format": "s16le",
        "frame_ms": FRAME_MS,
    }
    tcp.sendall((json.dumps(hello) + "\n").encode())

    f = tcp.makefile("rb")
    line = f.readline()
    if not line:
        raise SystemExit("El servidor cerró la conexión durante el handshake")
    resp = json.loads(line)
    if resp.get("type") != "welcome":
        raise SystemExit(f"Handshake rechazado: {resp}")
    session = resp["session"]
    udp_port_server = resp["udp_port"]
    print(f"Conectado: sesión={session} transporte={args.transport} udp_servidor={udp_port_server}")

    # Hilo para responder a los pong / detectar cierre del servidor.
    stop = threading.Event()
    server_closed = threading.Event()

    def reader():
        try:
            for line in f:
                try:
                    msg = json.loads(line)
                except Exception:
                    continue
                if msg.get("type") == "bye":
                    print(f"El servidor envió bye: {msg.get('reason')}")
                    server_closed.set()
        except Exception:
            pass
        stop.set()

    threading.Thread(target=reader, daemon=True).start()

    def make_frame(seq):
        if samples_src is not None:
            start = (seq * FRAME_SAMPLES) % total_samples
            out = []
            for i in range(FRAME_SAMPLES):
                out.append(samples_src[(start + i) % total_samples])
            return struct.pack("<%dh" % FRAME_SAMPLES, *out)
        t0 = seq * FRAME_SAMPLES
        amp = int(32767 * args.amp)
        return struct.pack(
            "<%dh" % FRAME_SAMPLES,
            *[int(amp * math.sin(2 * math.pi * args.tone * (t0 + i) / RATE)) for i in range(FRAME_SAMPLES)],
        )

    frames = int(args.duration * 1000 / FRAME_MS)
    sent = dropped = 0
    start = time.monotonic()
    ping_every = 1.0
    next_ping = ping_every
    for seq in range(frames):
        if stop.is_set() and server_closed.is_set():
            break
        if args.drop and (seq % 100) < args.drop * 100:
            dropped += 1
            packet = b""
        else:
            payload = make_frame(seq)
            ts_ms = int(seq * FRAME_MS)
            packet = HEADER.pack(session, seq & 0xFFFFFFFF, ts_ms) + payload

        if args.transport == "udp":
            if packet:
                udp.sendto(packet, (args.host, udp_port_server))
        else:
            if packet:
                tcp.sendall(struct.pack("<I", len(packet)) + packet)

        if packet:
            sent += 1
        elapsed = time.monotonic() - start
        if args.transport == "udp" and elapsed >= next_ping:
            try:
                tcp.sendall(b'{"type":"ping"}\n')
            except OSError:
                break
            next_ping += ping_every

        target = start + (seq + 1) * (FRAME_MS / 1000.0)
        delay = target - time.monotonic()
        if delay > 0:
            time.sleep(delay)

    print(f"Enviados {sent} frames ({sent * FRAME_MS / 1000:.1f} s), descartados a propósito {dropped}")
    try:
        tcp.close()
    except OSError:
        pass


if __name__ == "__main__":
    main()
