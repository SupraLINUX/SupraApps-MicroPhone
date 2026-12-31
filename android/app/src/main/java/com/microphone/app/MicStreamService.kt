package com.microphone.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.ConnectException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.NoRouteToHostException
import java.net.Socket
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.min
import kotlin.math.sqrt

/**
 * Servicio en primer plano que captura el micrófono y lo transmite a la app de Linux
 * usando el protocolo MicroPhone v1 (ver docs/protocol.md).
 */
class MicStreamService : Service() {

    companion object {
        private const val CHANNEL_ID = "microphone_stream"
        private const val NOTIFICATION_ID = 1001

        const val ACTION_START = "com.microphone.app.action.START"
        const val ACTION_STOP = "com.microphone.app.action.STOP"
        const val EXTRA_NAME = "server_name"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_TRANSPORT = "transport" // "udp" (normal) o "tcp" (solo desarrollo)

        const val SAMPLE_RATE = 48000
        const val FRAME_SAMPLES = 480
        const val FRAME_MS = 10
        const val PACKET_BYTES = 12 + FRAME_SAMPLES * 2

        fun start(context: Context, server: DiscoveredServer) {
            val intent = Intent(context, MicStreamService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_NAME, server.name)
                putExtra(EXTRA_HOST, server.host)
                putExtra(EXTRA_PORT, server.port)
            }
            context.startForegroundService(intent)
        }

        /** Solo para desarrollo: prueba por USB con `adb reverse tcp:47800 tcp:47800`. */
        fun startDevUsb(context: Context) {
            val intent = Intent(context, MicStreamService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_NAME, "PC (USB, desarrollo)")
                putExtra(EXTRA_HOST, "127.0.0.1")
                putExtra(EXTRA_PORT, 47800)
                putExtra(EXTRA_TRANSPORT, "tcp")
            }
            context.startForegroundService(intent)
        }

        fun stop(context: Context) {
            val intent = Intent(context, MicStreamService::class.java).apply { action = ACTION_STOP }
            try {
                context.startService(intent)
            } catch (_: Exception) {
                context.stopService(Intent(context, MicStreamService::class.java))
            }
        }
    }

    @Volatile
    private var streamThread: Thread? = null

    @Volatile
    private var stopRequested = false

    @Volatile
    private var activeRecord: AudioRecord? = null

    @Volatile
    private var activeTcp: Socket? = null

    @Volatile
    private var remoteNote: String? = null

    private class StreamError(message: String) : Exception(message)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> {
                val name = intent.getStringExtra(EXTRA_NAME) ?: "Computadora"
                val host = intent.getStringExtra(EXTRA_HOST)
                val port = intent.getIntExtra(EXTRA_PORT, 47800)
                val transport = intent.getStringExtra(EXTRA_TRANSPORT) ?: "udp"
                if (host.isNullOrBlank() || port !in 1..65535) {
                    stopSelf()
                    return START_NOT_STICKY
                }

                abortCurrent()
                stopRequested = false
                remoteNote = null
                createNotificationChannel()
                try {
                    startForegroundCompat(buildNotification("Conectando…", name))
                } catch (e: Exception) {
                    StreamBus.setStatus(StreamStatus.Error("No se pudo iniciar el servicio: ${e.message ?: "permiso denegado"}"))
                    stopSelf()
                    return START_NOT_STICKY
                }
                StreamBus.resetTelemetry()
                StreamBus.setStatus(StreamStatus.Connecting(name, host, port))

                val thread = Thread({ runStream(name, host, port, transport) }, "microphone-stream")
                streamThread = thread
                thread.start()
            }
            ACTION_STOP -> stopSelf()
            else -> stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun abortCurrent() {
        stopRequested = true
        try {
            activeRecord?.stop()
        } catch (_: Exception) {
        }
        try {
            activeTcp?.close()
        } catch (_: Exception) {
        }
        val thread = streamThread
        if (thread != null && thread !== Thread.currentThread()) {
            try {
                thread.join(800)
            } catch (_: InterruptedException) {
            }
        }
        streamThread = null
    }

    override fun onDestroy() {
        abortCurrent()
        val status = StreamBus.status.value
        if (status is StreamStatus.Connecting || status is StreamStatus.Streaming) {
            StreamBus.setStatus(StreamStatus.Idle)
        }
        StreamBus.resetTelemetry()
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Exception) {
        }
        super.onDestroy()
    }

    private fun runStream(serverName: String, host: String, port: Int, transport: String) {
        var tcp: Socket? = null
        var udp: DatagramSocket? = null
        var record: AudioRecord? = null
        var wakeLock: PowerManager.WakeLock? = null
        var wifiLock: WifiManager.WifiLock? = null
        var controlThread: Thread? = null
        var pingThread: Thread? = null
        val running = AtomicBoolean(true)

        try {
            val socket = Socket()
            tcp = socket
            activeTcp = socket
            socket.tcpNoDelay = true
            socket.connect(InetSocketAddress(host, port), 5000)
            socket.soTimeout = 5000
            val output = BufferedOutputStream(socket.getOutputStream())
            val input = BufferedInputStream(socket.getInputStream())
            val outLock = Any()

            val isUdp = transport == "udp"
            val udpSock: DatagramSocket? = if (isUdp) DatagramSocket().also { udp = it } else null
            val deviceLabel = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
                .replaceFirstChar { if (it.isLowerCase()) it.titlecase() else it.toString() }

            val hello = JSONObject().apply {
                put("type", "hello")
                put("version", 1)
                put("device", deviceLabel)
                put("transport", transport)
                put("udp_port", if (isUdp) udpSock!!.localPort else 0)
                put("sample_rate", SAMPLE_RATE)
                put("channels", 1)
                put("format", "s16le")
                put("frame_ms", FRAME_MS)
            }
            synchronized(outLock) {
                output.write((hello.toString() + "\n").toByteArray(Charsets.UTF_8))
                output.flush()
            }

            val line = readLine(input, 4096) ?: throw StreamError("La computadora cerró la conexión")
            val resp = JSONObject(line)
            when (resp.optString("type")) {
                "welcome" -> Unit
                "busy" -> throw StreamError(resp.optString("reason", "La computadora ya tiene un teléfono conectado"))
                else -> throw StreamError(resp.optString("reason", "La computadora rechazó la conexión"))
            }
            val session = resp.optLong("session").toInt()
            val serverUdpPort = resp.optInt("udp_port", port)
            if (isUdp) udpSock!!.connect(InetSocketAddress(host, serverUdpPort))
            socket.soTimeout = 0

            val minBuf = AudioRecord.getMinBufferSize(
                SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            )
            if (minBuf <= 0) throw StreamError("Este teléfono no permite capturar audio a 48 kHz")
            val audioFormat = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                .build()
            val rec = AudioRecord.Builder()
                .setAudioSource(MediaRecorder.AudioSource.MIC)
                .setAudioFormat(audioFormat)
                .setBufferSizeInBytes(maxOf(minBuf, FRAME_SAMPLES * 2 * 4))
                .build()
            record = rec
            activeRecord = rec
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                throw StreamError("No se pudo inicializar el micrófono")
            }
            rec.startRecording()
            if (rec.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                throw StreamError("No se pudo iniciar el micrófono")
            }

            wakeLock = (getSystemService(Context.POWER_SERVICE) as PowerManager)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "MicroPhone:stream")
                .apply {
                    setReferenceCounted(false)
                    acquire()
                }
            val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            @Suppress("DEPRECATION")
            val wifiMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            } else {
                WifiManager.WIFI_MODE_FULL_HIGH_PERF
            }
            wifiLock = wifi?.createWifiLock(wifiMode, "MicroPhone:stream")?.apply {
                setReferenceCounted(false)
                acquire()
            }

            StreamBus.setStatus(
                StreamStatus.Streaming(serverName, host, port, transport, System.currentTimeMillis()),
            )
            updateNotification(buildNotification("Transmitiendo", serverName))

            // Lee mensajes del servidor (bye) y detecta el cierre de la conexión.
            controlThread = Thread({
                try {
                    while (running.get() && !stopRequested) {
                        val l = readLine(input, 2048) ?: break
                        val m = try {
                            JSONObject(l)
                        } catch (_: Exception) {
                            continue
                        }
                        if (m.optString("type") == "bye") {
                            remoteNote = m.optString("reason").ifBlank { "La computadora se desconectó" }
                            break
                        }
                    }
                } catch (_: Exception) {
                }
                if (!stopRequested) {
                    running.set(false)
                    try {
                        rec.stop()
                    } catch (_: Exception) {
                    }
                }
            }, "microphone-control")
            controlThread.start()

            // Ping por TCP en modo UDP para mantener viva la sesión en el servidor.
            if (isUdp) {
                pingThread = Thread({
                    val ping = "{\"type\":\"ping\"}\n".toByteArray(Charsets.UTF_8)
                    try {
                        while (running.get() && !stopRequested) {
                            Thread.sleep(1000)
                            if (!running.get() || stopRequested) break
                            synchronized(outLock) {
                                output.write(ping)
                                output.flush()
                            }
                        }
                    } catch (_: Exception) {
                    }
                }, "microphone-ping")
                pingThread.start()
            }

            val frame = ShortArray(FRAME_SAMPLES)
            val tmp = ShortArray(FRAME_SAMPLES)
            val startedAt = SystemClock.elapsedRealtime()
            val tcpFrame = if (!isUdp) ByteArray(4 + PACKET_BYTES) else null
            if (tcpFrame != null) {
                ByteBuffer.wrap(tcpFrame).order(ByteOrder.LITTLE_ENDIAN).putInt(PACKET_BYTES)
            }
            var seq = 0
            var sent = 0L
            var lastUiAt = 0L
            var levelSmooth = 0f

            while (running.get() && !stopRequested) {
                var filled = 0
                while (filled < FRAME_SAMPLES && running.get() && !stopRequested) {
                    val n = try {
                        rec.read(tmp, 0, FRAME_SAMPLES - filled)
                    } catch (_: Exception) {
                        if (stopRequested) -1 else throw StreamError(remoteNote ?: "Se perdió la entrada del micrófono")
                    }
                    if (n < 0) {
                        if (!stopRequested) throw StreamError(remoteNote ?: "Se perdió la conexión con la computadora")
                        break
                    }
                    if (n == 0) continue
                    System.arraycopy(tmp, 0, frame, filled, n)
                    filled += n
                }
                if (filled < FRAME_SAMPLES || stopRequested) break

                val elapsedMs = (SystemClock.elapsedRealtime() - startedAt).toInt()
                val packet = ByteBuffer.allocate(PACKET_BYTES).order(ByteOrder.LITTLE_ENDIAN)
                packet.putInt(session)
                packet.putInt(seq)
                packet.putInt(elapsedMs)
                packet.asShortBuffer().put(frame)
                val bytes = packet.array()

                if (isUdp) {
                    try {
                        udpSock!!.send(DatagramPacket(bytes, bytes.size))
                    } catch (_: IOException) {
                        // Paquete descartado (p. ej. ICMP port unreachable transitorio)
                    }
                } else {
                    val tf = tcpFrame!!
                    System.arraycopy(bytes, 0, tf, 4, PACKET_BYTES)
                    try {
                        synchronized(outLock) {
                            output.write(tf)
                            output.flush()
                        }
                    } catch (_: IOException) {
                        if (!stopRequested) {
                            throw StreamError(remoteNote ?: "Se perdió la conexión con la computadora")
                        }
                    }
                }
                seq++
                sent++

                val now = SystemClock.elapsedRealtime()
                if (lastUiAt == 0L || now - lastUiAt >= 80) {
                    lastUiAt = now
                    var sum = 0.0
                    for (s in frame) {
                        val v = s / 32768.0
                        sum += v * v
                    }
                    val rms = sqrt(sum / FRAME_SAMPLES).toFloat()
                    val raw = min(1f, sqrt(rms * 3f))
                    levelSmooth = if (raw > levelSmooth) {
                        levelSmooth * 0.4f + raw * 0.6f
                    } else {
                        levelSmooth * 0.8f + raw * 0.2f
                    }
                    StreamBus.level.value = levelSmooth
                    StreamBus.framesSent.value = sent
                }
            }

            if (!stopRequested) {
                throw StreamError(remoteNote ?: "Se perdió la conexión con la computadora")
            }
        } catch (e: Throwable) {
            if (!stopRequested) {
                StreamBus.setStatus(StreamStatus.Error(friendlyError(e)))
            }
        } finally {
            running.set(false)
            try {
                record?.stop()
            } catch (_: Exception) {
            }
            try {
                record?.release()
            } catch (_: Exception) {
            }
            if (activeRecord === record) activeRecord = null
            try {
                udp?.close()
            } catch (_: Exception) {
            }
            try {
                tcp?.close()
            } catch (_: Exception) {
            }
            if (activeTcp === tcp) activeTcp = null
            controlThread?.let { t ->
                if (t !== Thread.currentThread()) {
                    try {
                        t.join(250)
                    } catch (_: InterruptedException) {
                    }
                }
            }
            pingThread?.let { t ->
                try {
                    t.join(250)
                } catch (_: InterruptedException) {
                }
            }
            try {
                wifiLock?.let { if (it.isHeld) it.release() }
            } catch (_: Exception) {
            }
            try {
                wakeLock?.let { if (it.isHeld) it.release() }
            } catch (_: Exception) {
            }
            StreamBus.level.value = 0f
            val status = StreamBus.status.value
            if (status is StreamStatus.Connecting || status is StreamStatus.Streaming) {
                StreamBus.setStatus(
                    if (stopRequested) {
                        StreamStatus.Idle
                    } else {
                        StreamStatus.Error(remoteNote ?: "Se perdió la conexión con la computadora")
                    },
                )
            }
            stopSelf()
        }
    }

    private fun friendlyError(e: Throwable): String = when (e) {
        is StreamError -> e.message ?: "No se pudo transmitir"
        is SocketTimeoutException -> "No se pudo conectar con la computadora (tiempo agotado). Verificá que la app siga abierta."
        is ConnectException -> "La computadora rechazó la conexión. ¿Sigue abierta la app en la PC?"
        is NoRouteToHostException, is UnknownHostException -> "No se pudo llegar a la computadora por la red."
        is SocketException -> "Se perdió la conexión con la computadora."
        is org.json.JSONException -> "La computadora envió una respuesta inesperada."
        is IOException -> "No se pudo conectar con la computadora."
        else -> e.message?.takeIf { it.isNotBlank() } ?: "Se perdió la conexión con la computadora."
    }

    private fun readLine(input: InputStream, max: Int): String? {
        val sb = StringBuilder()
        while (true) {
            val b = input.read()
            if (b == -1) return if (sb.isEmpty()) null else sb.toString()
            if (b == '\n'.code) return sb.toString()
            if (b != '\r'.code && sb.length < max) sb.append(b.toChar())
        }
    }

    private fun createNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (nm.getNotificationChannel(CHANNEL_ID) == null) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Transmisión de micrófono",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "Muestra el estado mientras el micrófono se transmite a la PC"
                setShowBadge(false)
            }
            nm.createNotificationChannel(channel)
        }
    }

    private fun buildNotification(action: String, serverName: String): Notification {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                this.flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            flags,
        )
        val stopIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, MicStreamService::class.java).setAction(ACTION_STOP),
            flags,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_mic)
            .setContentTitle("MicroPhone")
            .setContentText("$action · $serverName")
            .setContentIntent(contentIntent)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(0, "Detener", stopIntent)
            .build()
    }

    private fun updateNotification(notification: Notification) {
        try {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            nm.notify(NOTIFICATION_ID, notification)
        } catch (_: Exception) {
        }
    }

    private fun startForegroundCompat(notification: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }
}
