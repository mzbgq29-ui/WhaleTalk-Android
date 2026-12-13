// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path

/** Draw only on the welcome surface, leaving controls and message text on solid backgrounds. */
@Composable internal fun StudioSea(modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val tide = if (LocalReduceMotion.current) null else {
        rememberInfiniteTransition(label = "海面").animateFloat(
            initialValue = 0f, targetValue = 1f,
            animationSpec = infiniteRepeatable(tween(7200, easing = FastOutSlowInEasing), RepeatMode.Reverse),
            label = "潮汐",
        )
    }
    Canvas(modifier) {
        val w = size.width
        val h = size.height
        val phase = tide?.value ?: 0.5f
        drawRect(Brush.linearGradient(listOf(colors.primaryContainer, colors.surface), Offset(w, 0f), Offset(0f, h)))
        val moon = Offset(w * 0.89f, h * 0.19f)
        drawCircle(colors.surface.copy(alpha = 0.26f), w * 0.145f, moon)
        drawCircle(colors.surface.copy(alpha = 0.56f), w * 0.083f, moon)
        repeat(3) { i ->
            val y = h * (0.65f + i * 0.13f)
            val shift = h * 0.08f * (if (i == 1) phase else 1f - phase)
            val wave = Path().apply {
                moveTo(0f, y)
                cubicTo(w * 0.33f, y + shift, w * 0.68f, y - shift, w, y - h * 0.23f)
                lineTo(w, h)
                lineTo(0f, h)
                close()
            }
            drawPath(wave, colors.primary.copy(alpha = 0.045f + 0.015f * i))
        }
    }
}
