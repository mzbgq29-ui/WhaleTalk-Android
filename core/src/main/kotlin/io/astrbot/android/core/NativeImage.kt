// SPDX-License-Identifier: MIT
package io.astrbot.android.core

/** Bulk image operations. Arrays are borrowed for the duration of a call only. */
object NativeImage {
    init { NativeCore.ensureLoaded() }

    data class QrAnalysis(val left: Int, val top: Int, val right: Int, val bottom: Int, val contentHash: Long) {
        val located: Boolean get() = left >= 0
    }

    fun analyzeQr(width: Int, height: Int, pixels: IntArray): QrAnalysis {
        val result = analyzeQrNative(width, height, pixels)
        return QrAnalysis(result[0].toInt(), result[1].toInt(), result[2].toInt(), result[3].toInt(), result[4])
    }

    /** Crop and nearest-neighbour scale in one operation, optionally adding a white margin. */
    @JvmStatic external fun cropScale(width: Int, height: Int, pixels: IntArray,
        left: Int, top: Int, cropWidth: Int, cropHeight: Int,
        outputWidth: Int, outputHeight: Int, margin: Int = 0): IntArray

    /** Decode one RAW RFB rectangle or bounded slab directly into the borrowed frame. */
    @JvmStatic external fun blitBgra(bytes: ByteArray, byteCount: Int, pixels: IntArray,
        frameWidth: Int, frameHeight: Int, x: Int, y: Int, width: Int, height: Int)

    @JvmStatic private external fun analyzeQrNative(width: Int, height: Int, pixels: IntArray): LongArray
}
