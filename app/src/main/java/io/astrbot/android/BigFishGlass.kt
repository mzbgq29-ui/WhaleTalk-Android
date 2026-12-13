// SPDX-License-Identifier: MIT
package io.astrbot.android

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.animation.core.snap
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt

internal val LocalBigFishCompact = staticCompositionLocalOf { false }

@Composable internal fun LiquidPanel(
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(20.dp),
    accent: Boolean = false,
    content: @Composable BoxScope.() -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val dark = LocalBigFishDark.current
    Surface(
        modifier = modifier,
        shape = shape,
        color = if (accent) colors.primaryContainer else colors.surface,
        border = BorderStroke(
            width = 0.75.dp,
            color = if (accent) colors.primary.copy(alpha = 0.22f)
            else colors.outlineVariant.copy(alpha = if (dark) 0.72f else 0.90f),
        ),
    ) {
        Box(content = content)
    }
}

@Composable internal fun LiquidButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    Button(
        onClick = onClick,
        modifier = modifier.heightIn(min = 50.dp),
        enabled = enabled,
        shape = RoundedCornerShape(14.dp),
        elevation = ButtonDefaults.buttonElevation(
            defaultElevation = 0.dp,
            pressedElevation = 0.dp,
            focusedElevation = 0.dp,
            hoveredElevation = 0.dp,
            disabledElevation = 0.dp,
        ),
        content = content,
    )
}

@Composable internal fun LiquidOutlinedButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    OutlinedButton(
        onClick = onClick,
        modifier = modifier.heightIn(min = 50.dp),
        enabled = enabled,
        shape = RoundedCornerShape(14.dp),
        border = BorderStroke(1.dp, if (enabled) colors.outlineVariant else colors.outlineVariant.copy(alpha = 0.5f)),
        colors = ButtonDefaults.outlinedButtonColors(
            containerColor = colors.surface,
            contentColor = colors.primary,
        ),
        content = content,
    )
}

@Composable internal fun LiquidChoice(
    selected: Boolean,
    onClick: () -> Unit,
    label: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val colors = MaterialTheme.colorScheme
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = label,
        modifier = modifier.heightIn(min = 44.dp),
        enabled = enabled,
        shape = CircleShape,
        border = FilterChipDefaults.filterChipBorder(
            enabled = enabled,
            selected = selected,
            borderColor = colors.outlineVariant,
            selectedBorderColor = colors.primary.copy(alpha = 0.28f),
            borderWidth = 0.9.dp,
            selectedBorderWidth = 1.dp,
        ),
        colors = FilterChipDefaults.filterChipColors(
            containerColor = colors.surface,
            labelColor = colors.onSurfaceVariant,
            selectedContainerColor = colors.primaryContainer,
            selectedLabelColor = colors.onPrimaryContainer,
        ),
    )
}

@Composable internal fun studioDockHeight() = with(LocalDensity.current) {
    48.dp + MaterialTheme.typography.labelSmall.lineHeight.toDp()
}

/**
 * Floating iOS 26-inspired Liquid Glass navigation dock with spring-driven sliding lens
 * and horizontal touch-scrub gesture support.
 */
@Composable internal fun <T> LiquidGlassBottomBar(
    items: List<T>,
    selected: T,
    onSelect: (T) -> Unit,
    label: (T) -> String,
    icon: @Composable (T, Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (items.isEmpty()) return
    val colors = MaterialTheme.colorScheme
    val dark = LocalBigFishDark.current
    val haptic = LocalHapticFeedback.current
    val density = LocalDensity.current

    val reduced = LocalReduceMotion.current
    val selectedIndex = items.indexOf(selected).coerceAtLeast(0)
    var dragging by remember { mutableStateOf(false) }
    var dragIndex by remember { mutableFloatStateOf(selectedIndex.toFloat()) }
    var lastHapticIndex by remember { mutableIntStateOf(selectedIndex) }
    val currentItems by rememberUpdatedState(items)
    val currentSelected by rememberUpdatedState(selected)
    val currentOnSelect by rememberUpdatedState(onSelect)

    val activeIndex by animateFloatAsState(
        targetValue = if (dragging) dragIndex else selectedIndex.toFloat(),
        animationSpec = if (dragging || reduced) snap() else spring(dampingRatio = 0.74f, stiffness = 440f),
        label = "glassPosition",
    )
    val pressure by animateFloatAsState(
        targetValue = if (dragging) 1f else 0f,
        animationSpec = if (reduced) snap() else spring(dampingRatio = 0.72f, stiffness = 420f),
        label = "glassPressure",
    )

    val dockGradient = if (dark) {
        Brush.verticalGradient(
            listOf(Color(0xFF233651).copy(alpha = 0.88f), Color(0xFF121F34).copy(alpha = 0.82f)),
        )
    } else {
        Brush.verticalGradient(
            listOf(Color.White.copy(alpha = 0.94f), Color(0xFFF1F6FF).copy(alpha = 0.86f)),
        )
    }
    val dockRim = if (dark) {
        Brush.verticalGradient(
            listOf(Color.White.copy(alpha = 0.22f), Color.White.copy(alpha = 0.05f)),
        )
    } else {
        Brush.verticalGradient(
            listOf(Color.White.copy(alpha = 0.98f), Color(0xFFC8D5E8).copy(alpha = 0.68f)),
        )
    }
    Box(
        modifier = modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .padding(horizontal = 20.dp, vertical = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        BoxWithConstraints(
            modifier = Modifier
                .widthIn(max = 440.dp)
                .fillMaxWidth()
                .height(studioDockHeight())
                .shadow(
                    elevation = 3.dp,
                    clip = false,
                    shape = CircleShape,
                    ambientColor = if (dark) Color.Black else colors.primary.copy(alpha = 0.18f),
                    spotColor = if (dark) Color.Black else Color(0xFF0F172A).copy(alpha = 0.22f),
                )
                .background(dockGradient, CircleShape)
                .border(1.dp, dockRim, CircleShape),
        ) {
            val horizontalPad = 5.dp
            val slotWidth = (maxWidth - horizontalPad * 2) / items.size
            val slotPx = with(density) { slotWidth.toPx() }.coerceAtLeast(1f)
            val padPx = with(density) { horizontalPad.toPx() }
            val currentSlotPx by rememberUpdatedState(slotPx)
            val currentPadPx by rememberUpdatedState(padPx)

            // Interactive horizontal drag across the entire glass dock
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .pointerInput(items.size) {
                        detectHorizontalDragGestures(
                            onDragStart = { offset ->
                                dragging = true
                                val idx = ((offset.x - currentPadPx) / currentSlotPx - 0.5f)
                                    .coerceIn(0f, (currentItems.size - 1).toFloat())
                                dragIndex = idx
                                lastHapticIndex = idx.roundToInt().coerceIn(0, currentItems.lastIndex)
                            },
                            onDragEnd = {
                                val targetIdx = dragIndex.roundToInt().coerceIn(0, currentItems.lastIndex)
                                dragging = false
                                val targetItem = currentItems[targetIdx]
                                if (targetItem != currentSelected) {
                                    currentOnSelect(targetItem)
                                }
                            },
                            onDragCancel = {
                                dragging = false
                            },
                            onHorizontalDrag = { change, _ ->
                                change.consume()
                                val idx = ((change.position.x - currentPadPx) / currentSlotPx - 0.5f)
                                    .coerceIn(0f, (currentItems.size - 1).toFloat())
                                dragIndex = idx
                                val hovered = idx.roundToInt().coerceIn(0, currentItems.lastIndex)
                                if (hovered != lastHapticIndex) {
                                    lastHapticIndex = hovered
                                    haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                }
                            },
                        )
                    },
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxSize()
                        .drawWithContent {
                            val center = Offset(padPx + (activeIndex + 0.5f) * slotPx, size.height / 2)
                            val stretch = if (dragging) abs(dragIndex - dragIndex.roundToInt()) else 0f
                            val halfWidth = slotPx * (0.48f + 0.07f * pressure + 0.22f * stretch)
                            val halfHeight = size.height * (0.425f + 0.055f * pressure)
                            val rect = Rect(center.x - halfWidth, center.y - halfHeight,
                                center.x + halfWidth, center.y + halfHeight)
                            val lens = Path().apply {
                                addRoundRect(RoundRect(rect, CornerRadius(halfHeight)))
                            }
                            clipPath(lens, ClipOp.Difference) { this@drawWithContent.drawContent() }
                            clipPath(lens) {
                                drawRect(Brush.verticalGradient(
                                    listOf(colors.primary.copy(alpha = if (dark) 0.23f else 0.14f),
                                        colors.primary.copy(alpha = 0.06f)),
                                    startY = rect.top, endY = rect.bottom))
                                val zoom = if (reduced) 1f else 1.04f + 0.06f * pressure
                                scale(zoom, zoom, center) {
                                    this@drawWithContent.drawContent()
                                }
                            }
                            drawPath(lens, Brush.linearGradient(listOf(
                                Color.White.copy(alpha = 0.92f), colors.primary.copy(alpha = 0.27f),
                                Color.Transparent, Color.White.copy(alpha = 0.84f)),
                                rect.topLeft, rect.bottomRight), style = Stroke(1.dp.toPx()))
                        }
                        .padding(horizontal = horizontalPad)
                        .selectableGroup(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    items.forEachIndexed { index, item ->
                        val isSelected = item == selected
                        val hoverFocus = if (dragging) abs(dragIndex - index) < 0.45f else isSelected
                        val itemTint by animateColorAsState(
                            targetValue = if (hoverFocus) colors.primary else colors.onSurfaceVariant,
                            animationSpec = if (reduced) snap() else tween(durationMillis = 180),
                            label = "dockItemTint",
                        )
                        val iconScale by animateFloatAsState(
                            targetValue = if (hoverFocus && !reduced) 1.04f else 1f,
                            animationSpec = if (reduced) snap() else spring(dampingRatio = 0.7f, stiffness = Spring.StiffnessMedium),
                            label = "dockItemScale",
                        )
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight()
                                .semantics(mergeDescendants = true) {
                                    role = Role.Tab
                                    this.selected = isSelected
                                }
                                .clickable(
                                    interactionSource = remember { MutableInteractionSource() },
                                    indication = null,
                                ) {
                                    if (!isSelected) {
                                        haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                        onSelect(item)
                                    }
                                },
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                        ) {
                            CompositionLocalProvider(LocalContentColor provides itemTint) {
                                Box(Modifier.graphicsLayer { scaleX = iconScale; scaleY = iconScale }) {
                                    icon(item, hoverFocus)
                                }
                            }
                            Spacer(Modifier.height(2.dp))
                            Text(
                                text = label(item),
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = if (hoverFocus) FontWeight.SemiBold else FontWeight.Medium,
                                color = itemTint,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}
