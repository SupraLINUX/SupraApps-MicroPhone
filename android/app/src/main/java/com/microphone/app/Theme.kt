package com.microphone.app

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

object MicColors {
    val Background = Color(0xFF101217)
    val Card = Color(0xFF1B1E26)
    val CardElevated = Color(0xFF242935)
    val Border = Color(0xFF2D323E)
    val Teal = Color(0xFF34C7A3)
    val TealDark = Color(0xFF0E3B32)
    val Text = Color(0xFFE8EBF2)
    val Muted = Color(0xFF98A1B3)
    val Amber = Color(0xFFF5B446)
    val Red = Color(0xFFF06969)
    val RedContainer = Color(0xFF3A1D1F)
}

private val MicroPhoneColorScheme = darkColorScheme(
    primary = MicColors.Teal,
    onPrimary = Color(0xFF04231C),
    primaryContainer = MicColors.TealDark,
    onPrimaryContainer = MicColors.Teal,
    secondary = MicColors.Teal,
    onSecondary = Color(0xFF04231C),
    background = MicColors.Background,
    onBackground = MicColors.Text,
    surface = MicColors.Card,
    onSurface = MicColors.Text,
    surfaceVariant = MicColors.CardElevated,
    onSurfaceVariant = MicColors.Muted,
    outline = MicColors.Border,
    error = MicColors.Red,
    onError = Color(0xFF2B0D0D),
    errorContainer = MicColors.RedContainer,
    onErrorContainer = Color(0xFFFFC9C9),
)

@Composable
fun MicroPhoneTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = MicroPhoneColorScheme, content = content)
}
