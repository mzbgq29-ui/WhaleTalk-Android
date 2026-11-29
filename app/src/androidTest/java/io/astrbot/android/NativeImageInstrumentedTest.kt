// SPDX-License-Identifier: MIT
package io.astrbot.android

import io.astrbot.android.core.NativeImage
import org.junit.Assert.*
import org.junit.Test

/** Executes the packaged Android library through real ART/JNI, without a QQ account. */
class NativeImageInstrumentedTest {
    @Test fun nativePixelsAndQrAnalysisRoundTripOnAndroid() {
        val frame = IntArray(12) { 17 }
        NativeImage.blitBgra(byteArrayOf(50, 40, 220.toByte(), 0, 7, 8, 9, 99), 8,
            frame, 4, 3, 1, 1, 2, 1)
        assertEquals(0xffdc2832.toInt(), frame[5])
        assertEquals(0xff090807.toInt(), frame[6])
        assertEquals(17, frame[4])
        assertArrayEquals(intArrayOf(0xffdc2832.toInt(), 0xffdc2832.toInt(),
            0xff090807.toInt(), 0xff090807.toInt()), NativeImage.cropScale(4, 3, frame, 1, 1, 2, 1, 4, 1))

        val payload = "https://txz.qq.com/p?k=WhaleTalkRustAndroidSmoke"
        val edge = 256
        val qr = QqLoginQr.renderArgb(payload, edge)
        val inspection = QqLoginQr.inspect(edge, edge, qr)
        assertEquals(payload, inspection.payload)
        assertTrue(inspection.hasDisplay)
        assertEquals(560, inspection.displayWidth)
        assertEquals(560, inspection.displayHeight)
        assertNotEquals(0L, inspection.contentHash)
        assertEquals(payload, QqLoginQr.decodeArgb(inspection.displayWidth, inspection.displayHeight,
            requireNotNull(inspection.displayArgb)))
    }
}
