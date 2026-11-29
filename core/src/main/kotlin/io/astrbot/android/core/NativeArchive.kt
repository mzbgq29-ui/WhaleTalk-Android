// SPDX-License-Identifier: MIT
package io.astrbot.android.core

/** Whole-archive native operation. The caller keeps the source descriptor open until completion. */
object NativeArchive {
    fun interface ProgressListener {
        /** [pendingLinks] is -1 during file extraction, and the link count before link creation. */
        fun onProgress(entries: Int, pendingLinks: Int)
    }

    suspend fun extract(
        descriptor: Int,
        offset: Long,
        length: Long,
        destination: String,
        expectedBytes: Long,
        replace: Boolean,
        progress: ProgressListener = ProgressListener { _, _ -> },
    ) {
        require(descriptor >= 0 && offset >= 0 && length > 0 && expectedBytes >= 0)
        NativeCore.ensureLoaded()
        NativeCore.withTask { cancellation ->
            extractNative(descriptor, offset, length, destination, expectedBytes, replace, progress, cancellation)
        }
    }

    @JvmStatic
    private external fun extractNative(
        descriptor: Int,
        offset: Long,
        length: Long,
        destination: String,
        expectedBytes: Long,
        replace: Boolean,
        progress: ProgressListener,
        cancellation: Long,
    )
}
