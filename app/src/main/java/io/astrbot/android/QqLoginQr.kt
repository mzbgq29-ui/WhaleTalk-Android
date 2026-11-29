// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.graphics.Bitmap
import android.graphics.Color
import io.astrbot.android.core.NativeImage
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.GlobalHistogramBinarizer
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel

/** How long a detected login QR stays "fresh", and how long it may vanish from the frame. */
enum class QrFreshness { NONE, FRESH, STALE, LOST }

internal data class QrBounds(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    val width: Int get() = (right - left + 1).coerceAtLeast(0)
    val height: Int get() = (bottom - top + 1).coerceAtLeast(0)
    fun padded(margin: Int, maxWidth: Int, maxHeight: Int) = QrBounds(
        (left - margin).coerceAtLeast(0),
        (top - margin).coerceAtLeast(0),
        (right + margin).coerceAtMost(maxWidth - 1),
        (bottom + margin).coerceAtMost(maxHeight - 1),
    )
}

internal data class QrInspection(
    val payload: String? = null,
    val bounds: QrBounds? = null,
    val contentHash: Long = 0L,
    val displayWidth: Int = 0,
    val displayHeight: Int = 0,
    val displayArgb: IntArray? = null,
) {
    val located: Boolean get() = bounds != null || !payload.isNullOrEmpty()
    val hasDisplay: Boolean get() = displayArgb != null && displayWidth > 0 && displayHeight > 0
}

/**
 * SnowLuma 2.4.2 has no stable QR or quick-login HTTP API.
 * Login codes are recovered from the existing VNC/RFB bitmap when possible.
 * If ZXing cannot decode QQ's styled QR, the white card is still cropped and enlarged
 * so another phone can scan the raw pixels.
 */
internal object QqLoginQr {
    const val STALE_AFTER_MS = 120_000L
    const val LOST_AFTER_MS = 3_000L
    const val SEARCHING_FOR_MS = 4_000L
    private const val DISPLAY_EDGE = 560

    fun isLikelyLoginPayload(text: String): Boolean {
        val trimmed = text.trim()
        if (trimmed.length < 8 || trimmed.length > 2048) return false
        if (trimmed.any { it.isISOControl() }) return false
        val lower = trimmed.lowercase()
        if (listOf("qq.com", "tencent.com", "qlogo.cn", "gtimg.cn").any { it in lower }) return true
        if (lower.startsWith("tencent://") || lower.startsWith("wtlogin://")) return true
        if (lower.startsWith("http://") || lower.startsWith("https://")) return false
        return trimmed.length >= 24 && trimmed.none { it.isWhitespace() }
    }

    fun freshness(now: Long, firstSeenAtMs: Long, lastSeenAtMs: Long): QrFreshness {
        if (firstSeenAtMs <= 0 || lastSeenAtMs <= 0) return QrFreshness.NONE
        if (now - lastSeenAtMs > LOST_AFTER_MS) return QrFreshness.LOST
        if (now - firstSeenAtMs > STALE_AFTER_MS) return QrFreshness.STALE
        return QrFreshness.FRESH
    }

    fun inspect(bitmap: Bitmap): QrInspection {
        if (bitmap.width <= 0 || bitmap.height <= 0) return QrInspection()
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        return inspect(bitmap.width, bitmap.height, pixels)
    }

    fun inspect(width: Int, height: Int, pixels: IntArray): QrInspection {
        if (!validPixels(width, height, pixels)) return QrInspection()
        val analysis = NativeImage.analyzeQr(width, height, pixels)
        val bounds = analysis.takeIf { it.located }?.let { QrBounds(it.left, it.top, it.right, it.bottom) }
        val payload = decodeBest(width, height, pixels, bounds)?.takeIf(::isLikelyLoginPayload)
        val displaySource = bounds ?: payload?.let { QrBounds(0, 0, width - 1, height - 1) }
        val hash = analysis.contentHash
        val display = when {
            !payload.isNullOrEmpty() -> {
                val edge = DISPLAY_EDGE
                Triple(edge, edge, renderArgb(payload, edge))
            }
            displaySource != null -> enlarge(width, height, pixels, displaySource.padded(8, width, height), DISPLAY_EDGE)
            else -> null
        }
        return QrInspection(
            payload = payload,
            bounds = bounds,
            contentHash = hash,
            displayWidth = display?.first ?: 0,
            displayHeight = display?.second ?: 0,
            displayArgb = display?.third,
        )
    }

    fun decode(bitmap: Bitmap): String? = inspect(bitmap).payload

    fun encode(text: String, size: Int = 512): Bitmap {
        val edge = size.coerceIn(128, 1024)
        return Bitmap.createBitmap(renderArgb(text, edge), edge, edge, Bitmap.Config.ARGB_8888)
    }

    fun displayBitmap(inspection: QrInspection): Bitmap? {
        val pixels = inspection.displayArgb ?: return null
        if (inspection.displayWidth <= 0 || inspection.displayHeight <= 0) return null
        return Bitmap.createBitmap(pixels, inspection.displayWidth, inspection.displayHeight, Bitmap.Config.ARGB_8888)
    }

    fun renderArgb(text: String, size: Int): IntArray {
        val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size, mapOf(
            com.google.zxing.EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M,
            com.google.zxing.EncodeHintType.MARGIN to 2,
            com.google.zxing.EncodeHintType.CHARACTER_SET to "UTF-8",
        ))
        val pixels = IntArray(size * size)
        for (y in 0 until size) {
            val row = y * size
            for (x in 0 until size) {
                pixels[row + x] = if (matrix.get(x, y)) Color.BLACK else Color.WHITE
            }
        }
        return pixels
    }

    fun decodeArgb(width: Int, height: Int, pixels: IntArray): String? {
        if (!validPixels(width, height, pixels)) return null
        val source = RGBLuminanceSource(width, height, pixels)
        val hints = mapOf(
            DecodeHintType.TRY_HARDER to true,
            DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
            DecodeHintType.CHARACTER_SET to "UTF-8",
        )
        val reader = QRCodeReader()
        listOf<LuminanceSource>(source, source.invert()).forEach { luminance ->
            listOf(HybridBinarizer(luminance), GlobalHistogramBinarizer(luminance)).forEach { binarizer ->
                reader.reset()
                val text = runCatching { reader.decode(BinaryBitmap(binarizer), hints).text?.trim() }.getOrNull()
                if (!text.isNullOrEmpty()) return text
            }
        }
        return null
    }

    fun locate(width: Int, height: Int, pixels: IntArray): QrBounds? {
        if (width < 32 || height < 32 || !validPixels(width, height, pixels)) return null
        return NativeImage.analyzeQr(width, height, pixels).takeIf { it.located }
            ?.let { QrBounds(it.left, it.top, it.right, it.bottom) }
    }

    private fun validPixels(width: Int, height: Int, pixels: IntArray): Boolean =
        width > 0 && height > 0 && width.toLong() * height <= pixels.size

    private fun decodeBest(width: Int, height: Int, pixels: IntArray, bounds: QrBounds?): String? {
        if (bounds != null) {
            val crop = bounds.padded(12, width, height)
            val extracted = extract(width, height, pixels, crop)
            decodeArgb(crop.width, crop.height, extracted)?.let { return it }
            val shortEdge = minOf(crop.width, crop.height)
            if (shortEdge in 1 until 420) {
                val scaled = scaleNearest(crop.width, crop.height, extracted, 2)
                decodeArgb(crop.width * 2, crop.height * 2, scaled)?.let { return it }
            }
        }
        val maxEdge = maxOf(width, height)
        val scales = buildList {
            if (maxEdge <= 1280) add(1000)
            if (maxEdge > 700) add(((800 * 1000) / maxEdge).coerceIn(200, 1000))
            add(((560 * 1000) / maxEdge).coerceIn(200, 1000))
        }.distinct()
        for (permille in scales) {
            val sourceWidth: Int
            val sourceHeight: Int
            val source: IntArray
            if (permille == 1000 || (width * permille / 1000) >= width) {
                sourceWidth = width; sourceHeight = height; source = pixels
            } else {
                sourceWidth = (width * permille / 1000).coerceAtLeast(1)
                sourceHeight = (height * permille / 1000).coerceAtLeast(1)
                source = scaleNearestTo(width, height, pixels, sourceWidth, sourceHeight)
            }
            decodeArgb(sourceWidth, sourceHeight, source)?.let { return it }
        }
        return null
    }

    private fun extract(width: Int, height: Int, pixels: IntArray, bounds: QrBounds): IntArray =
        NativeImage.cropScale(width, height, pixels, bounds.left, bounds.top, bounds.width, bounds.height,
            bounds.width, bounds.height)

    private fun enlarge(width: Int, height: Int, pixels: IntArray, bounds: QrBounds, target: Int): Triple<Int, Int, IntArray> {
        val margin = 16
        val inner = target - margin * 2
        val scale = inner.toDouble() / maxOf(bounds.width, bounds.height)
        val dw = (bounds.width * scale).toInt().coerceAtLeast(1)
        val dh = (bounds.height * scale).toInt().coerceAtLeast(1)
        val output = NativeImage.cropScale(width, height, pixels, bounds.left, bounds.top, bounds.width, bounds.height,
            dw, dh, margin)
        return Triple(dw + margin * 2, dh + margin * 2, output)
    }

    private fun scaleNearest(width: Int, height: Int, pixels: IntArray, factor: Int): IntArray =
        scaleNearestTo(width, height, pixels, width * factor, height * factor)

    private fun scaleNearestTo(width: Int, height: Int, pixels: IntArray, newWidth: Int, newHeight: Int): IntArray =
        NativeImage.cropScale(width, height, pixels, 0, 0, width, height, newWidth, newHeight)
}
