# MicroPhone

Convertí tu teléfono Android en un micrófono inalámbrico para Linux: la app de Android captura el micrófono y lo transmite por la red local; la app de Linux lo publica como una entrada de audio real del sistema (PipeWire / PulseAudio) llamada **MicroPhone**, utilizable desde Discord, OBS, el navegador o cualquier app que grabe audio.

- **App de Linux**: Rust + egui, un solo binario, empaquetada como **AppImage**.
- **App Android**: Kotlin + Jetpack Compose, servicio en primer plano, empaquetada como **APK**.
- **Descubrimiento automático** por mDNS/DNS-SD: abrís las dos apps, en el teléfono aparece la computadora y tocás para conectarte. Sin configuración ni datos técnicos.

```
Android (AudioRecord 48 kHz mono) ──TCP handshake + UDP audio──▶ Linux (buffer de jitter) ──▶ PipeWire/PulseAudio ──▶ "MicroPhone" (fuente virtual)
```

## Capturas

| Linux | Android |
|---|---|
| <img src="docs/screenshots/linux-esperando.png?v=2" alt="MicroPhone en Linux esperando al teléfono" height="420"> | <img src="docs/screenshots/android-buscar.png?v=2" alt="MicroPhone en Android buscando computadoras" height="420"> |
| <img src="docs/screenshots/linux-conectado.png" alt="MicroPhone en Linux transmitiendo desde el teléfono" height="420"> | <img src="docs/screenshots/android-transmitiendo.png?v=2" alt="MicroPhone en Android transmitiendo en vivo" height="420"> |

Arriba: antes de conectar. Abajo: transmitiendo. Las dos apps siguen el tema claro/oscuro del sistema; las capturas muestran el tema oscuro (hacé clic en una para verla completa).

## Uso

1. **En la PC**: abrí `MicroPhone-x86_64.AppImage` (o `microphone` si compilaste desde el código). Se crea el micrófono virtual **MicroPhone** y queda disponible un icono en la bandeja del sistema. Opcionalmente, para tenerlo en el menú de aplicaciones con su ícono propio: `./MicroPhone-x86_64.AppImage --install` (y `--uninstall` para quitarlo).
2. **En el teléfono**: abrí la app **MicroPhone**. En “Elegí tu computadora” va a aparecer `MicroPhone (nombre-de-tu-pc)`; tocá esa tarjeta.
3. La primera vez Android pide permiso de micrófono (y de notificaciones): aceptá.
4. Cuando la app dice **Transmitiendo en vivo**, elegí **MicroPhone** como dispositivo de entrada en la app que quieras usar (Discord, OBS, Zoom, navegador, etc.).
5. Para terminar, tocá **Desconectar** en el teléfono, **Desconectar** en la PC, o la acción **Detener** de la notificación.

### App de Linux

- **Encabezado**: pill de estado global (*Activo*, *Esperando* o *Error*) junto al icono y nombre de la app.
- **Card de sesión (héroe)**: cuando hay un teléfono conectado muestra el dispositivo, el estado en vivo (“En vivo por Wi-Fi · tiempo”) y el botón principal **Desconectar** a ancho completo. Si no hay teléfono muestra el estado vacío *“Esperando tu teléfono…”* con una ilustración animada y la ayuda desplegable *“¿No aparece tu computadora?”* (con las direcciones IP para la conexión manual).
- **Audio**: vúmetro en dBFS con **peak-hold** y zonas de color (verde/ámbar/rojo), control de **ganancia** (0–200 %, doble clic restablece al 100 %), interruptor **Silenciar micrófono** y estadísticas en cuatro columnas (recibidos, perdidos, descartados, búfer). Si el micrófono virtual falla aparece una tarjeta de error con **Reintentar**.
- **Detalles técnicos**: sección colapsable con estado del servidor y del micrófono virtual, nombre del equipo, direcciones IP, cliente conectado y formato de audio.
- **Pie**: selector de **Tema** (*Auto* / *Claro* / *Oscuro*), interruptor *Mantener abierto en la bandeja al cerrar* y versión. En modo *Auto* sigue la preferencia del sistema consultando el XDG Desktop Portal (`org.freedesktop.appearance / color-scheme`) y escuchando sus cambios en vivo, independientemente de que la ventana corra por X11/XWayland o Wayland. La preferencia elegida se guarda en `~/.config/microphone/config.json`.
- **Temas**: paleta oscura y paleta clara con el mismo layout y jerarquía.
- **Icono e integración**: la app usa el identificador `com.microphone.app` (WM_CLASS/app_id, archivo `.desktop` y juego de iconos 128/256/512 + `.DirIcon` dentro del AppImage). Para el menú de aplicaciones tiene su propia integración XDG: `MicroPhone-x86_64.AppImage --install` copia el AppImage a `~/.local/bin/MicroPhone.AppImage`, crea `~/.local/share/applications/com.microphone.app.desktop` (`Icon=com.microphone.app`) y los iconos en `~/.local/share/icons/hicolor`. Se usa el id `com.microphone.app` en lugar del nombre `microphone` porque en los temas de íconos de KDE (Breeze y SupraLINUX) existe un ícono llamado `microphone`; si la entrada del menú se llama `microphone.desktop` (como hace Gearlever, que deriva el nombre de `Name=MicroPhone`), la búsqueda del menú de KDE muestra ese ícono del tema en vez del de la app. `--uninstall` quita el acceso, los iconos y la copia del AppImage.
- **Tipografía**: Inter embebida en el binario (Regular, Medium, SemiBold y Bold; licencia SIL OFL en `linux/assets/fonts/`).
- **Bandeja del sistema**: al cerrar la ventana la app queda en segundo plano si está marcada la opción *Mantener abierto en la bandeja al cerrar la ventana*. El menú del icono permite **Mostrar ventana**, **Desconectar teléfono**, **Silenciar micrófono** y **Salir**; un clic en el icono vuelve a mostrar la ventana.
- **Instancia única**: si abrís la app dos veces, la segunda instancia muestra un aviso (“ya hay otra instancia abierta”) y se cierra sin crear otro micrófono virtual ni un anuncio mDNS duplicado.
- Al salir (cerrando la ventana sin bandeja o desde **Salir** en la bandeja) se envía el aviso de baja mDNS para que el teléfono quite la computadora de la lista de inmediato.
- Opciones de línea de comandos: `--port <puerto>` (por defecto 47800), `--headless` (sin interfaz gráfica), `--install` / `--uninstall` (acceso en el menú de aplicaciones con su ícono), `--help`, `--version`.

> Nota sobre Wayland: la ventana se muestra mediante XWayland (backend X11) cuando está disponible, porque el backend Wayland de winit no permite ocultar y volver a mostrar ventanas. En un entorno Wayland puro sin XWayland la opción de bandeja queda deshabilitada y cerrar la ventana termina la app.

### App Android

- Lista de computadoras encontradas en la red; un toque en una tarjeta conecta. La app verifica cada segundo que cada computadora listada siga aceptando conexiones: si cerrás la app de Linux, la tarjeta desaparece en pocos segundos aunque Android conserve entradas viejas en su caché mDNS; cuando la volvés a abrir, reaparece sola.
- **Tema claro/oscuro**: sigue automáticamente la preferencia del sistema (modo claro u oscuro de Android), con las mismas paletas que la app de Linux (incluidas las barras de estado/navegación).
- Mientras transmite muestra el nivel del micrófono, tiempo, frames enviados y un botón **Desconectar**; también aparece una notificación persistente con acción **Detener**.
- La transmisión sigue funcionando con la pantalla apagada (servicio en primer plano de tipo micrófono + wake lock + Wi-Fi lock). En el borde inferior hay un acceso directo para desactivar la optimización de batería si el sistema corta la transmisión al bloquear el teléfono.
- ¿No aparece la computadora? Se puede tocar **Buscar de nuevo** o abrir **“¿No aparece tu computadora?”** para ingresar la IP manualmente (por defecto puerto 47800).

### Conexión por USB

No hace falta ADB ni nada técnico para el usuario final: si activás **anclaje a red por USB** (*USB tethering*) en el teléfono, la computadora aparece en la lista igual que por Wi-Fi y la transmisión funciona por el cable.

El modo `adb reverse tcp:47800 tcp:47800` (transporte TCP) existe **solo como herramienta de desarrollo** en la variante *debug* del APK; no aparece en el APK release.

## Compilar

Requisitos generales: Linux x86_64, Rust (probado con 1.100), JDK 17–21 para Android, `curl`, `unzip`.

### App de Linux → AppImage

```bash
./scripts/build-appimage.sh
# Resultado: dist/MicroPhone-x86_64.AppImage
```

El script compila el binario release (`cargo build --release`) y descarga automáticamente `linuxdeploy` y `appimagetool` en `.tools/` (ignorado por git). Para solo reempaquetar sin recompilar: `SKIP_BUILD=1 ./scripts/build-appimage.sh`.

Dependencias de ejecución: PipeWire con `pipewire-pulse` (o PulseAudio) y `libpulse.so.0`. El AppImage no incluye bibliotecas de sistema (glibc, GPU, Wayland/X11, libpulse); se compiló sobre una base Ubuntu 26.04, por lo que requiere una glibc igual o más nueva que la de esa base.

Pruebas unitarias del receptor (buffer de jitter y protocolo):

```bash
cd linux && cargo test
```

### App Android → APK

```bash
./scripts/setup-android-sdk.sh   # una sola vez: cmdline-tools + platform 35 + build-tools 35.0.0
export ANDROID_HOME="$HOME/Android/Sdk"
./scripts/build-android.sh       # release firmado -> dist/MicroPhone.apk
./scripts/build-android.sh debug # debug (incluye botón [DEV] de USB por adb) -> dist/MicroPhone-debug.apk
```

- La primera compilación release genera un keystore local en `android/keystore/` (ignorado por git; podés regenerarlo con `scripts/create-keystore.sh`). Guardá esa carpeta: permite actualizar el APK instalado sin desinstalar.
- El script usa JDK 21 si lo encuentra en `/usr/lib/jvm/java-21-openjdk-amd64` (AGP 8.7 no es compatible con JDK 25); también podés exportar `JAVA_HOME` apuntando a un JDK 17/21.
- Paquete release: `com.microphone.app`. Debug: `com.microphone.app.debug` (se pueden instalar juntos).

Instalar por ADB:

```bash
adb install -r dist/MicroPhone.apk
```

## Probar sin teléfono

`scripts/test_sender.py` habla el protocolo v1 y sirve para probar el micrófono virtual y el receptor:

```bash
# Con la app de Linux abierta (o ./linux/target/release/microphone --headless):
python3 scripts/test_sender.py --tone 440 --duration 3            # envía un tono por UDP
python3 scripts/test_sender.py --transport tcp --tone 440 --duration 3
# En otra terminal, grabá desde la fuente virtual y escuchá el tono:
pw-record --target MicroPhone --rate 48000 --channels 1 --format s16 /tmp/prueba.wav
```

## Solución de problemas

- **El teléfono no encuentra la PC**: verificá que ambos estén en la misma red Wi-Fi y que la app de Linux esté abierta. Probá **Buscar de nuevo**. Algunos routers bloquean multicast entre dispositivos (aislamiento de clientes): en ese caso usá la conexión manual por IP (la IP se muestra en la tarjeta *Conexión* de la app de Linux) o el anclaje por USB.
- **“La computadora rechazó la conexión”**: se cerró la app de Linux o cambió el puerto.
- **“Ya hay un teléfono conectado”**: solo se admite un cliente a la vez; desconectá el otro.
- **No aparece “MicroPhone” como entrada en la app de audio**: comprobá en el panel de sonido del sistema que exista la fuente `MicroPhone`; si el micrófono virtual figura inactivo, mirá el mensaje de error en la app de Linux y pulsá **Reintentar**.
- **Puerto ocupado (`47800`)**: `microphone --port 47900` y en el teléfono usá la conexión manual con esa IP y puerto.
- **Se corta con la pantalla apagada en el teléfono**: desactivá la optimización de batería para MicroPhone (opción al pie de la app Android y también en Ajustes → Batería).
- **La app quedó oculta y no sé cómo mostrarla**: hacé clic en el icono de MicroPhone en la bandeja del sistema (KDE Plasma, XFCE, Cinnamon, etc.).

## Estructura del repositorio

```
linux/                 App de escritorio (Rust + egui)
  src/protocol.rs      Constantes y parseo del protocolo v1
  src/jitter.rs        Buffer de jitter adaptativo (+ tests)
  src/pulse.rs         Cliente libpulse mínimo (dlopen) para cargar módulos
  src/virtual_mic.rs   FIFO + module-pipe-source, limpieza de módulos huérfanos
  src/audio.rs         Hilo que ordena/aplica ganancia y escribe al FIFO
  src/server.rs        Servidor TCP/UDP (handshake, audio, ping/bye, un cliente)
  src/discovery.rs     Publicación mDNS/DNS-SD
  src/tray.rs          Icono y menú de bandeja (StatusNotifierItem con ksni)
  src/app.rs           Interfaz gráfica
  assets/, packaging/  Iconos, fuentes Inter y .desktop
android/               App Android (Kotlin + Jetpack Compose)
  app/src/main/java/com/microphone/app/
    MainActivity.kt    Interfaz Compose
    MicStreamService.kt Servicio en primer plano: AudioRecord → red
    ServerDiscovery.kt  Descubrimiento mDNS con NsdManager
    StreamBus.kt       Estado compartido
scripts/               Compilación, SDK, keystore y emisor de prueba
docs/protocol.md       Especificación del protocolo MicroPhone v1
dist/                  Artefactos generados (AppImage, APK) — no versionados
```

## Desarrollo

- `main`: versiones estables (tags).
- `develop`: integración.
- Ramas de trabajo: `feat/linux-core`, `feat/android-app`, `feat/packaging`, etc., integradas a `develop` mediante merges `--no-ff`.

El protocolo entre ambas apps está documentado en [`docs/protocol.md`](docs/protocol.md). Resumen: descubrimiento mDNS `_microphone._tcp`, handshake JSON sobre TCP (puerto 47800), audio PCM s16le mono 48 kHz en frames de 10 ms (960 bytes) por UDP (o con prefijo de longitud por TCP), ping/pong por TCP y mensaje `bye` al desconectar.

Probado en: KDE Plasma sobre Wayland con XWayland, PipeWire 1.6.2, Rust 1.100, JDK 21, Samsung Galaxy S22 Ultra (SM-S908E) con Android 16; también con el emisor de prueba en Python y en modo headless.

## Limitaciones conocidas

- Un teléfono por vez.
- El audio viaja sin cifrar por la red local (pensado para LAN doméstica). El servidor solo acepta paquetes de audio de la IP y puerto del cliente que hizo el handshake.
- Latencia típica: ~50–90 ms (Wi-Fi + búfer de 30 ms + PipeWire); no está pensado para monitoreo en tiempo real ni grabación de estudio.
- En Wayland puro (sin XWayland) no se puede ocultar/restaurar la ventana a la bandeja con el backend actual de winit.
- El AppImage se compila sobre la glibc de la distro anfitriona; para distros más viejas conviene compilarlo en una base con glibc más antigua.

## Licencia

Apache License 2.0 — ver [`LICENSE`](LICENSE) y [`NOTICE`](NOTICE).

La app de Linux incluye la tipografía [Inter](https://rsms.me/inter/) de Rasmus Andersson bajo SIL Open Font License 1.1 (`linux/assets/fonts/LICENSE-Inter.txt`).
