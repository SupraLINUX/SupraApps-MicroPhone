package com.microphone.app

import kotlinx.coroutines.flow.MutableStateFlow

/** Estado de la transmisión que comparten el servicio y la interfaz. */
sealed interface StreamStatus {
    data object Idle : StreamStatus
    data class Connecting(val serverName: String, val host: String, val port: Int) : StreamStatus
    data class Streaming(
        val serverName: String,
        val host: String,
        val port: Int,
        val transport: String,
        val startedAtMs: Long,
    ) : StreamStatus

    data class Error(val message: String) : StreamStatus
}

/** Estado observable de la transmisión (nivel de entrada, frames enviados). */
object StreamBus {
    val status = MutableStateFlow<StreamStatus>(StreamStatus.Idle)
    val level = MutableStateFlow(0f)
    val framesSent = MutableStateFlow(0L)

    fun setStatus(value: StreamStatus) {
        status.value = value
    }

    fun resetTelemetry() {
        level.value = 0f
        framesSent.value = 0L
    }

    fun clearError() {
        if (status.value is StreamStatus.Error) {
            status.value = StreamStatus.Idle
        }
    }
}
