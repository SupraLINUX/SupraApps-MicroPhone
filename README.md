# MicroPhone

Convertí tu teléfono Android en un micrófono inalámbrico (o por USB) para Linux: la app de Android captura el micrófono y lo transmite por la red local a la app de Linux, que lo publica como una entrada de audio real del sistema (PipeWire/PulseAudio) llamada **MicroPhone**.

- `linux/`: app de escritorio (Rust + egui) y empaquetado AppImage.
- `android/`: app Android (Kotlin + Jetpack Compose) y APK.
- `scripts/`: compilación, pruebas y empaquetado.
- `docs/`: protocolo y notas.

El protocolo de comunicación está documentado en [`docs/protocol.md`](docs/protocol.md).

> Estado: en desarrollo.
