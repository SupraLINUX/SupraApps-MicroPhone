# Protocolo MicroPhone v1

Transporte en tiempo real entre la app Android (emisor) y la app Linux (receptor y micrófono virtual).

## Puertos

| Uso | Protocolo | Puerto por defecto |
|-----|-----------|--------------------|
| Control (handshake, ping, cierre) | TCP | 47800 |
| Audio | UDP | 47800 (informado en `welcome`) |

El puerto se puede cambiar en la app de Linux con `--port`; el puerto UDP se informa siempre en el `welcome`.

## Descubrimiento (mDNS / DNS-SD)

- Servicio: `_microphone._tcp.local.`
- Instancia: `MicroPhone (<hostname>)`
- Host: `<hostname>.local.`
- Puerto: el TCP de control (por defecto 47800)
- TXT: `version=1`, `name=<nombre visible>`

La app Android usa `NsdManager` para listar los servicios y muestra cada instancia para conectarse con un toque.

## Handshake (TCP)

El cliente abre TCP contra el host/puerto del servicio y envía una línea JSON UTF-8 terminada en `\n`:

```json
{"type":"hello","version":1,"device":"SM-S908E","transport":"udp","udp_port":0,"sample_rate":48000,"channels":1,"format":"s16le","frame_ms":10}
```

- `transport`: `"udp"` (Wi‑Fi/LAN, por defecto) o `"tcp"` (túnel por USB con `adb reverse`, usado solo en desarrollo porque `adb reverse` no reenvía UDP). Para el usuario final el camino USB es el anclaje de red por USB, que usa el mismo transporte UDP que Wi‑Fi.
- `udp_port`: puerto local desde el que el cliente enviará los datagramas (informativo, 0 si no aplica). El servidor responde igualmente al origen del primer paquete válido.
- Solo se admite `sample_rate=48000`, `channels=1`, `format="s16le"`, `frame_ms=10`.

Respuesta correcta:

```json
{"type":"welcome","version":1,"session":305419896,"udp_port":47800,"frame_ms":10}
```

- `session`: entero sin signo de 32 bits elegido por el servidor; identifica la sesión de audio.
- `udp_port`: puerto UDP del servidor.

Respuestas de error (el servidor cierra la conexión después):

```json
{"type":"busy","reason":"Ya hay un dispositivo conectado"}
{"type":"error","reason":"Versión de protocolo no soportada"}
```

Solo se admite un cliente a la vez. Si el handshake no se completa en 5 s, el servidor cierra la conexión.

## Audio por UDP (`transport="udp"`)

Cada datagrama contiene un paquete binario en little-endian:

| Offset | Tamaño | Campo |
|--------|--------|-------|
| 0 | 4 | `session` (u32) |
| 4 | 4 | `seq` (u32), empieza en 0 y se incrementa en 1 por frame |
| 8 | 4 | `timestamp_ms` (u32), milisegundos desde el inicio de la captura |
| 12 | 960 | PCM s16le mono 48 kHz (480 muestras = 10 ms) |

Total: 972 bytes. El servidor descarta los paquetes cuyo `session` no coincida con la sesión activa o que no provengan de la IP del cliente que hizo el handshake.

## Audio por TCP (`transport="tcp"`)

Tras el `welcome`, sobre la misma conexión TCP el cliente envía cada paquete binario (mismo formato de 972 bytes) precedido por su longitud en u32 little-endian:

```
[length u32 = 972][session u32][seq u32][timestamp_ms u32][960 bytes PCM]
```

Este modo sirve para USB con `adb reverse tcp:47800 tcp:47800` y como alternativa si la red bloquea UDP.

## Mensajes de control posteriores (solo `transport="udp"`)

Líneas JSON terminadas en `\n` sobre la conexión TCP:

- Cliente → servidor: `{"type":"ping"}` cada 1–2 s. El servidor responde `{"type":"pong"}`.
- Servidor → cliente: `{"type":"bye","reason":"..."}` antes de cerrar (por ejemplo, desconexión desde la app de Linux).

En `transport="tcp"` la conexión se mantiene por el flujo de audio; el servidor cierra si pasan más de 5 s sin paquetes o si el socket se cierra.

## Temporización en el receptor

- Buffer de jitter adaptativo con objetivo de 3 frames (30 ms); si se supera ~80 ms se descartan frames para acotar la latencia; ante huecos se rellena con silencio y se registran las pérdidas.
- Al cerrarse la sesión se vacía el buffer y se dejan de reproducir frames de esa sesión.
