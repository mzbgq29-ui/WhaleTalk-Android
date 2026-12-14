// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.unit.dp

/** The opaque ground prevents text bleed. Only the highlights and the rim transmit the sea. */
@Composable internal fun Modifier.studioGlass(
    shape: Shape = MaterialTheme.shapes.large,
    tint: Color = MaterialTheme.colorScheme.primary,
    overSea: Boolean = false,
): Modifier {
    val dark = LocalBigFishDark.current
    val surface = MaterialTheme.colorScheme.surface
    val rim = Brush.linearGradient(listOf(
        Color.White.copy(alpha = if (dark) .32f else 1f), tint.copy(alpha = if (dark) .13f else .08f),
        Color.White.copy(alpha = if (dark) .08f else .7f), tint.copy(alpha = .18f),
    ))
    return clip(shape).background(surface.copy(alpha = if (overSea) .62f else 1f))
        .background(Brush.linearGradient(listOf(
            Color.White.copy(alpha = if (dark) .07f else .38f), Color.Transparent,
            tint.copy(alpha = if (dark) .075f else .045f),
        ))).border(1.dp, rim, shape)
}

/** The paths and shaders are sized once. The moving layer only translates at draw time. */
@Composable internal fun StudioSea(modifier: Modifier = Modifier, moving: Boolean = true) {
    val dark = LocalBigFishDark.current
    val tide = if (!moving || LocalReduceMotion.current) null else {
        rememberInfiniteTransition(label = "海面").animateFloat(
            initialValue = -1f, targetValue = 1f,
            animationSpec = infiniteRepeatable(tween(8200, easing = FastOutSlowInEasing), RepeatMode.Reverse),
            label = "潮汐",
        )
    }
    Box(modifier.drawWithCache {
        val w = size.width
        val h = size.height
        val base = Brush.linearGradient(if (dark) listOf(Color(0xFF1B304C), Color(0xFF182944), Color(0xFF203766))
            else listOf(Color(0xFFF8FCFF), Color(0xFFE4F3FF), Color(0xFFCFDFFF)))
        val highlight = Brush.radialGradient(listOf(if (dark) Color(0x6645DACD) else Color(0xB585F1EF),
            Color.Transparent), Offset(w * .96f, h * .19f), w * .50f)
        val indigo = Brush.radialGradient(listOf(if (dark) Color(0x883F52AB) else Color(0x898591FF),
            Color.Transparent), Offset(w * .77f, h * .91f), w * .6f)
        val line = Brush.horizontalGradient(listOf(Color.Transparent, Color.White.copy(alpha = if (dark) .18f else .68f),
            Color.White.copy(alpha = if (dark) .62f else .94f)))
        val layers = List(3) { i ->
            val y = h * (.54f + i * .13f)
            val path = Path().apply {
                moveTo(-w * .15f, y)
                cubicTo(w * .27f, y - .36f * h, w * .52f, h * (1.18f - .03f * i), w * .89f, h * (.23f + .17f * i))
                cubicTo(w * .99f, h * (.01f + .17f * i), w * 1.09f, .07f * h, w * 1.22f, .10f * h)
                lineTo(w * 1.22f, h * 1.2f)
                lineTo(-w * .15f, h * 1.2f)
                close()
            }
            val fill = Brush.linearGradient(listOf(Color.White.copy(alpha = if (dark) .07f else .45f),
                Color.Transparent, if (dark) Color(0x705686D6) else Color(0x98719BFF)), Offset(0f, y), Offset(w, y))
            path to fill
        }
        val glint = Stroke(width = 1.dp.toPx())
        onDrawBehind {
            drawRect(base)
            drawRect(highlight)
            drawRect(indigo)
            val phase = tide?.value ?: 0f
            layers.forEachIndexed { i, (path, fill) ->
                translate(left = (if (i == 1) -.045f else .032f) * phase * w, top = i * .018f * phase * h) {
                    drawPath(path, fill)
                    drawPath(path, line, style = glint)
                }
            }
        }
    })
}

/** One continuous surface for the primary controls, with a specular edge. */
@Composable internal fun StudioTidePanel(
    moving: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = MaterialTheme.shapes.extraLarge
    val dark = LocalBigFishDark.current
    val edge = Brush.linearGradient(listOf(Color.White.copy(alpha = if (dark) .42f else 1f),
        Color.Transparent, MaterialTheme.colorScheme.primary.copy(alpha = .22f), Color.White.copy(alpha = .52f)))
    Box(Modifier.fillMaxWidth().clip(shape).border(1.dp, edge, shape)) {
        StudioSea(Modifier.matchParentSize(), moving)
        val compact = LocalBigFishCompact.current
        Column(Modifier.fillMaxWidth().padding(if (compact) 11.dp else 18.dp),
            verticalArrangement = Arrangement.spacedBy(if (compact) 8.dp else 12.dp), content = content)
    }
}

/** Keep the dock's hit area separate while softening the end of a continuing list. */
@Composable internal fun Modifier.studioScrollEdge(scroll: ScrollState): Modifier {
    val surface = MaterialTheme.colorScheme.background
    return drawWithCache {
        val height = 14.dp.toPx().coerceAtMost(size.height)
        val fade = Brush.verticalGradient(listOf(surface.copy(alpha = 0f), surface),
            startY = size.height - height, endY = size.height)
        onDrawWithContent {
            drawContent()
            if (scroll.canScrollForward && height > 0f) {
                drawRect(fade, topLeft = Offset(0f, size.height - height),
                    size = androidx.compose.ui.geometry.Size(size.width, height))
            }
        }
    }
}
