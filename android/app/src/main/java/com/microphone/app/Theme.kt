package com.microphone.app

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Colores propios de la app (equivalentes a las paletas oscura/clara de la app de Linux). */
data class MicPalette(
    val background: Color,
    val card: Color,
    val cardElevated: Color,
    val border: Color,
    val teal: Color,
    val tealDark: Color,
    val text: Color,
    val muted: Color,
    val amber: Color,
    val red: Color,
    val redContainer: Color,
    val dangerText: Color,
    val dangerTextSoft: Color,
    val onRed: Color,
)

val DarkMicPalette = MicPalette(
    background = Color(0xFF101217),
    card = Color(0xFF1B1E26),
    cardElevated = Color(0xFF242935),
    border = Color(0xFF2D323E),
    teal = Color(0xFF34C7A3),
    tealDark = Color(0xFF0E3B32),
    text = Color(0xFFE8EBF2),
    muted = Color(0xFF98A1B3),
    amber = Color(0xFFF5B446),
    red = Color(0xFFF06969),
    redContainer = Color(0xFF3A1D1F),
    dangerText = Color(0xFFFFC9C9),
    dangerTextSoft = Color(0xFFFFDADA),
    onRed = Color(0xFF2B0D0D),
)

val LightMicPalette = MicPalette(
    background = Color(0xFFF3F5F8),
    card = Color(0xFFFFFFFF),
    cardElevated = Color(0xFFE9ECF2),
    border = Color(0xFFDDE2EA),
    teal = Color(0xFF087F69),
    tealDark = Color(0xFFD5F2EA),
    text = Color(0xFF141821),
    muted = Color(0xFF667085),
    amber = Color(0xFF966000),
    red = Color(0xFFC53030),
    redContainer = Color(0xFFFDECEC),
    dangerText = Color(0xFFA62222),
    dangerTextSoft = Color(0xFF7A2D2D),
    onRed = Color(0xFFFFFFFF),
)

val LocalMicPalette = staticCompositionLocalOf { DarkMicPalette }

private val DarkColorScheme = darkColorScheme(
    primary = DarkMicPalette.teal,
    onPrimary = Color(0xFF04231C),
    primaryContainer = DarkMicPalette.tealDark,
    onPrimaryContainer = DarkMicPalette.teal,
    secondary = DarkMicPalette.teal,
    onSecondary = Color(0xFF04231C),
    background = DarkMicPalette.background,
    onBackground = DarkMicPalette.text,
    surface = DarkMicPalette.card,
    onSurface = DarkMicPalette.text,
    surfaceVariant = DarkMicPalette.cardElevated,
    onSurfaceVariant = DarkMicPalette.muted,
    outline = DarkMicPalette.border,
    error = DarkMicPalette.red,
    onError = DarkMicPalette.onRed,
    errorContainer = DarkMicPalette.redContainer,
    onErrorContainer = DarkMicPalette.dangerText,
)

private val LightColorScheme = lightColorScheme(
    primary = LightMicPalette.teal,
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = LightMicPalette.tealDark,
    onPrimaryContainer = LightMicPalette.teal,
    secondary = LightMicPalette.teal,
    onSecondary = Color(0xFFFFFFFF),
    background = LightMicPalette.background,
    onBackground = LightMicPalette.text,
    surface = LightMicPalette.card,
    onSurface = LightMicPalette.text,
    surfaceVariant = LightMicPalette.cardElevated,
    onSurfaceVariant = LightMicPalette.muted,
    outline = LightMicPalette.border,
    error = LightMicPalette.red,
    onError = Color(0xFFFFFFFF),
    errorContainer = LightMicPalette.redContainer,
    onErrorContainer = LightMicPalette.dangerText,
)

@Composable
fun MicroPhoneTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    val palette = if (darkTheme) DarkMicPalette else LightMicPalette
    val colorScheme = if (darkTheme) DarkColorScheme else LightColorScheme
    CompositionLocalProvider(LocalMicPalette provides palette) {
        MaterialTheme(colorScheme = colorScheme, content = content)
    }
}
