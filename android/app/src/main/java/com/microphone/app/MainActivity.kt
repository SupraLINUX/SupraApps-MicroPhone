package com.microphone.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {
    private lateinit var discovery: ServerDiscovery

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
        )
        discovery = ServerDiscovery(this)
        setContent {
            MicroPhoneTheme {
                MicroPhoneScreen(discovery)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        discovery.start()
    }

    override fun onStop() {
        discovery.stop()
        super.onStop()
    }
}

@Composable
private fun MicroPhoneScreen(discovery: ServerDiscovery) {
    val context = LocalContext.current
    val servers by discovery.servers.collectAsState()
    val status by StreamBus.status.collectAsState()
    val level by StreamBus.level.collectAsState()
    val framesSent by StreamBus.framesSent.collectAsState()

    var pendingServer by remember { mutableStateOf<DiscoveredServer?>(null) }
    var permissionDenied by remember { mutableStateOf(false) }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { result ->
        val granted = result[Manifest.permission.RECORD_AUDIO] == true
        val server = pendingServer
        pendingServer = null
        if (granted && server != null) {
            permissionDenied = false
            MicStreamService.start(context, server)
        } else if (!granted) {
            permissionDenied = true
        }
    }

    fun connectTo(server: DiscoveredServer) {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            permissionDenied = false
            MicStreamService.start(context, server)
        } else {
            pendingServer = server
            val permissions = mutableListOf(Manifest.permission.RECORD_AUDIO)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                permissions.add(Manifest.permission.POST_NOTIFICATIONS)
            }
            permissionLauncher.launch(permissions.toTypedArray())
        }
    }

    Scaffold(
        containerColor = MicColors.Background,
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { innerPadding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp),
        ) {
            Spacer(Modifier.height(14.dp))
            Text("MicroPhone", fontSize = 30.sp, fontWeight = FontWeight.Bold, color = MicColors.Text)
            Text("Usá tu teléfono como micrófono para la PC", fontSize = 14.sp, color = MicColors.Muted)
            Spacer(Modifier.height(20.dp))

            when (val s = status) {
                is StreamStatus.Connecting -> ConnectingCard(s.serverName)
                is StreamStatus.Streaming -> StreamingCard(s, level, framesSent)
                is StreamStatus.Error -> ErrorCard(s.message, onDismiss = { StreamBus.clearError() })
                StreamStatus.Idle -> Unit
            }

            if (permissionDenied && status is StreamStatus.Idle) {
                Spacer(Modifier.height(12.dp))
                PermissionCard(
                    onOpenSettings = {
                        val intent = Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.parse("package:${context.packageName}"),
                        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        context.startActivity(intent)
                    },
                )
            }

            if (status is StreamStatus.Idle || status is StreamStatus.Error) {
                Spacer(Modifier.height(8.dp))
                SectionLabel("ELEGÍ TU COMPUTADORA")
                Spacer(Modifier.height(10.dp))

                if (servers.isEmpty()) {
                    SearchingCard()
                } else {
                    servers.forEach { server ->
                        key(server.key) {
                            ServerCard(server = server, onClick = { connectTo(server) })
                            Spacer(Modifier.height(10.dp))
                        }
                    }
                }

                Spacer(Modifier.height(4.dp))
                OutlinedButton(
                    onClick = { discovery.restart() },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(50.dp),
                    shape = RoundedCornerShape(14.dp),
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = MicColors.Text),
                ) {
                    Icon(painterResource(R.drawable.ic_refresh), contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("Buscar de nuevo", fontSize = 15.sp)
                }

                Spacer(Modifier.height(8.dp))
                ManualConnectSection(onConnect = { connectTo(it) })

                if (BuildConfig.DEBUG) {
                    DevUsbSection()
                }
            }

            Spacer(Modifier.height(12.dp))
            BatteryHint(active = status is StreamStatus.Streaming)
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun SectionLabel(text: String) {
    Text(
        text,
        fontSize = 12.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 1.2.sp,
        color = MicColors.Muted,
    )
}

@Composable
private fun CardBox(content: @Composable () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MicColors.Card),
        shape = RoundedCornerShape(20.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        content()
    }
}

@Composable
private fun ConnectingCard(serverName: String) {
    CardBox {
        Row(Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
            CircularProgressIndicator(Modifier.size(26.dp), color = MicColors.Teal, strokeWidth = 3.dp)
            Spacer(Modifier.width(16.dp))
            Column {
                Text(
                    "Conectando con $serverName…",
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = MicColors.Text,
                )
                Text(
                    "Asegurate de que la app siga abierta en la PC.",
                    fontSize = 12.5.sp,
                    color = MicColors.Muted,
                )
            }
        }
    }
}

@Composable
private fun StreamingCard(status: StreamStatus.Streaming, level: Float, framesSent: Long) {
    val context = LocalContext.current
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(status.startedAtMs) {
        while (true) {
            now = System.currentTimeMillis()
            delay(1000)
        }
    }
    val elapsed = ((now - status.startedAtMs) / 1000).coerceAtLeast(0)
    val elapsedText = "%02d:%02d".format(elapsed / 60, elapsed % 60)

    CardBox {
        Column(Modifier.padding(20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier
                        .size(10.dp)
                        .clip(CircleShape)
                        .background(MicColors.Teal),
                )
                Spacer(Modifier.width(10.dp))
                Column {
                    Text(
                        "Transmitiendo en vivo",
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = MicColors.Text,
                    )
                    Text(status.serverName, fontSize = 13.sp, color = MicColors.Muted)
                }
            }

            Spacer(Modifier.height(18.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Nivel de micrófono", fontSize = 12.5.sp, color = MicColors.Muted)
                Text("${(level * 100).roundToInt()} %", fontSize = 12.5.sp, color = MicColors.Muted)
            }
            Spacer(Modifier.height(8.dp))
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(10.dp)
                    .clip(RoundedCornerShape(5.dp))
                    .background(MicColors.CardElevated),
            ) {
                Box(
                    Modifier
                        .fillMaxWidth(level.coerceIn(0f, 1f))
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(5.dp))
                        .background(if (level > 0.85f) MicColors.Amber else MicColors.Teal),
                )
            }

            Spacer(Modifier.height(18.dp))
            Row(Modifier.fillMaxWidth()) {
                StatColumn("Tiempo", elapsedText, Modifier.weight(1f))
                StatColumn("Frames", framesSent.toString(), Modifier.weight(1f))
                StatColumn("Calidad", "48 kHz", Modifier.weight(1f))
            }

            Spacer(Modifier.height(18.dp))
            Button(
                onClick = { MicStreamService.stop(context) },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(52.dp),
                shape = RoundedCornerShape(14.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = MicColors.Red,
                    contentColor = Color(0xFF2B0D0D),
                ),
            ) {
                Icon(painterResource(R.drawable.ic_stop), contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Desconectar", fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun StatColumn(label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(value, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = MicColors.Text)
        Text(label, fontSize = 11.5.sp, color = MicColors.Muted)
    }
}

@Composable
private fun ErrorCard(message: String, onDismiss: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MicColors.RedContainer),
        shape = RoundedCornerShape(20.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(18.dp)) {
            Text(
                "No se pudo conectar",
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                color = Color(0xFFFFC9C9),
            )
            Spacer(Modifier.height(6.dp))
            Text(message, fontSize = 13.5.sp, lineHeight = 19.sp, color = Color(0xFFFFDADA))
            Spacer(Modifier.height(4.dp))
            TextButton(
                onClick = onDismiss,
                colors = ButtonDefaults.textButtonColors(contentColor = MicColors.Teal),
            ) {
                Text("Entendido", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun PermissionCard(onOpenSettings: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MicColors.Card),
        shape = RoundedCornerShape(20.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(18.dp)) {
            Text(
                "Permiso de micrófono necesario",
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                color = MicColors.Text,
            )
            Spacer(Modifier.height(6.dp))
            Text(
                "MicroPhone necesita acceder al micrófono para poder transmitir. Podés habilitarlo desde los ajustes de la app.",
                fontSize = 13.sp,
                lineHeight = 19.sp,
                color = MicColors.Muted,
            )
            Spacer(Modifier.height(4.dp))
            TextButton(
                onClick = onOpenSettings,
                colors = ButtonDefaults.textButtonColors(contentColor = MicColors.Teal),
            ) {
                Text("Abrir ajustes de la app", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun SearchingCard() {
    CardBox {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            CircularProgressIndicator(Modifier.size(28.dp), color = MicColors.Teal, strokeWidth = 3.dp)
            Spacer(Modifier.height(14.dp))
            Text(
                "Buscando computadoras…",
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                color = MicColors.Text,
            )
            Spacer(Modifier.height(6.dp))
            Text(
                "Abrí MicroPhone en la PC y asegurate de que el teléfono y la computadora estén en la misma red Wi-Fi.",
                fontSize = 12.5.sp,
                lineHeight = 18.sp,
                color = MicColors.Muted,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun ServerCard(server: DiscoveredServer, onClick: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MicColors.Card),
        shape = RoundedCornerShape(18.dp),
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(18.dp))
            .clickable(onClick = onClick),
    ) {
        Row(
            Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier
                    .size(44.dp)
                    .clip(CircleShape)
                    .background(MicColors.TealDark),
                contentAlignment = Alignment.Center,
            ) {
                Image(
                    painterResource(R.drawable.ic_computer),
                    contentDescription = null,
                    modifier = Modifier.size(24.dp),
                    colorFilter = ColorFilter.tint(MicColors.Teal),
                )
            }
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Text(server.name, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = MicColors.Text)
                Text("Tocá para conectar", fontSize = 12.5.sp, color = MicColors.Muted)
            }
            Image(
                painterResource(R.drawable.ic_chevron_right),
                contentDescription = null,
                modifier = Modifier.size(24.dp),
                colorFilter = ColorFilter.tint(MicColors.Muted),
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ManualConnectSection(onConnect: (DiscoveredServer) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var text by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }

    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
        TextButton(onClick = { open = !open }) {
            Text(
                if (open) "Ocultar conexión manual" else "¿No aparece tu computadora?",
                fontSize = 13.sp,
                color = MicColors.Muted,
            )
        }
        if (open) {
            OutlinedTextField(
                value = text,
                onValueChange = {
                    text = it
                    error = null
                },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true,
                label = { Text("Dirección de la PC (ej. 192.168.1.41)") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                shape = RoundedCornerShape(14.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedBorderColor = MicColors.Teal,
                    unfocusedBorderColor = MicColors.Border,
                    focusedLabelColor = MicColors.Teal,
                    unfocusedLabelColor = MicColors.Muted,
                    focusedTextColor = MicColors.Text,
                    unfocusedTextColor = MicColors.Text,
                    cursorColor = MicColors.Teal,
                ),
            )
            if (error != null) {
                Text(
                    error ?: "",
                    fontSize = 12.sp,
                    color = MicColors.Red,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 4.dp, start = 4.dp),
                )
            }
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = {
                    val parsed = parseManualAddress(text)
                    if (parsed == null) {
                        error = "Ingresá una dirección válida, por ejemplo 192.168.1.41"
                    } else {
                        onConnect(parsed)
                    }
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
                shape = RoundedCornerShape(14.dp),
            ) {
                Text("Conectar")
            }
        }
    }
}

private fun parseManualAddress(input: String): DiscoveredServer? {
    val raw = input.trim().removePrefix("http://").removePrefix("https://").trimEnd('/')
    if (raw.isEmpty()) return null
    val host: String
    val port: Int
    if (raw.contains(":")) {
        val idx = raw.lastIndexOf(':')
        host = raw.substring(0, idx).trim()
        port = raw.substring(idx + 1).toIntOrNull() ?: return null
    } else {
        host = raw
        port = 47800
    }
    if (host.isEmpty() || host.any { it.isWhitespace() } || port !in 1..65535) return null
    return DiscoveredServer(name = "Computadora ($host)", host = host, port = port)
}

@Composable
private fun DevUsbSection() {
    val context = LocalContext.current
    TextButton(
        onClick = { MicStreamService.startDevUsb(context) },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text("[DEV] Conectar por USB (adb reverse, TCP)", fontSize = 12.sp, color = MicColors.Amber)
    }
}

@Composable
private fun BatteryHint(active: Boolean) {
    val context = LocalContext.current
    val pm = remember { context.getSystemService(Context.POWER_SERVICE) as PowerManager }
    val ignoring = remember(active) { pm.isIgnoringBatteryOptimizations(context.packageName) }
    if (!ignoring) {
        TextButton(
            onClick = {
                try {
                    val intent = Intent(
                        Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                        Uri.parse("package:${context.packageName}"),
                    )
                    context.startActivity(intent)
                } catch (_: Exception) {
                    try {
                        context.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
                    } catch (_: Exception) {
                    }
                }
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                "¿Se corta al bloquear el teléfono? Desactivar el ahorro de batería",
                fontSize = 12.sp,
                color = MicColors.Muted,
                textAlign = TextAlign.Center,
            )
        }
    }
}
