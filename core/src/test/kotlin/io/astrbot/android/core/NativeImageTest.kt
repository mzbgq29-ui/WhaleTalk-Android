// SPDX-License-Identifier: MIT
package io.astrbot.android.core

import java.io.IOException
import kotlin.random.Random
import org.junit.Assert.*
import org.junit.Test

class NativeImageTest {
    @Test fun bulkPixelsMatchScalarReferenceAcrossOffsetsAndSlabs() {
        val width = 211
        val height = 53
        val actual = IntArray(width * height) { 0x10203040 }
        val expected = actual.copyOf()
        val random = Random(1024)
        var y = 5
        for (rows in listOf(31, 10)) {
            val w = 197
            val bytes = random.nextBytes(w * rows * 4 + 73)
            NativeImage.blitBgra(bytes, w * rows * 4, actual, width, height, 7, y, w, rows)
            for (dy in 0 until rows) for (dx in 0 until w) {
                val at = (dy * w + dx) * 4
                expected[(y + dy) * width + 7 + dx] = 0xff000000.toInt() or
                    ((bytes[at + 2].toInt() and 255) shl 16) or
                    ((bytes[at + 1].toInt() and 255) shl 8) or (bytes[at].toInt() and 255)
            }
            y += rows
        }
        assertArrayEquals(expected, actual)
    }

    @Test fun cropScaleMatchesNearestNeighbourAndKeepsWhiteMargin() {
        val source = IntArray(11 * 9) { it * 177_131 }
        for ((outW, outH) in listOf(3 to 2, 19 to 13, 1 to 1)) {
            val expected = IntArray((outW + 4) * (outH + 4)) { -1 }
            for (y in 0 until outH) for (x in 0 until outW) {
                expected[(y + 2) * (outW + 4) + x + 2] = source[(3 + y * 4 / outH) * 11 + 2 + x * 6 / outW]
            }
            assertArrayEquals(expected, NativeImage.cropScale(11, 9, source, 2, 3, 6, 4, outW, outH, 2))
        }
    }

    @Test fun flatFrameRetainsLegacyUnsignedContentHash() {
        val width = 67
        val height = 41
        val pixel = 0xff123456.toInt()
        val analysis = NativeImage.analyzeQr(width, height, IntArray(width * height) { pixel })
        assertFalse(analysis.located)
        val luminance = (0x12 * 54 + 0x34 * 183 + 0x56 * 19) shr 8
        var expected = 0x9e3779b97f4a7c15uL xor width.toULong() xor (height.toULong() shl 16)
        repeat(32 * 32) { expected = expected * 1099511628211uL xor luminance.toULong() }
        assertEquals(expected.toLong(), analysis.contentHash)
    }

    @Test fun invalidInputsFailWithoutChangingTheFramebuffer() {
        val frame = IntArray(20) { 17 }
        val expected = frame.copyOf()
        for (operation in listOf<() -> Unit>(
            { NativeImage.blitBgra(ByteArray(16), 16, frame, 5, 4, 4, 3, 2, 2) },
            { NativeImage.blitBgra(ByteArray(15), 16, frame, 5, 4, 0, 0, 2, 2) },
            { NativeImage.blitBgra(ByteArray(16), 15, frame, 5, 4, 0, 0, 2, 2) },
            { NativeImage.blitBgra(ByteArray(16), 16, frame, Int.MAX_VALUE, Int.MAX_VALUE, 0, 0, 2, 2) },
            { NativeImage.cropScale(5, 4, frame, -1, 0, 2, 2, 2, 2) },
            { NativeImage.analyzeQr(5, 5, frame) },
        )) {
            try { operation(); fail("Invalid image input was accepted") } catch (_: IOException) { }
            assertArrayEquals(expected, frame)
        }
    }
}
