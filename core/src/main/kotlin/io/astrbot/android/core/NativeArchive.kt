// SPDX-License-Identifier: MIT
package io.astrbot.android.core

/** Whole-archive native operation. The caller keeps the source descriptor open until completion. */
object NativeArchive {
    fun interface ProgressListener {
        /** [pendingLinks] is -1 during file extraction, and the link count before link creation. */
        fun onProgress(entries: Int, pendingLinks: Int)
    }

    fun interface ManifestProgressListener {
        fun onProgress(name: String, writtenBytes: Long, totalBytes: Long)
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

    /** Single-pass streaming SHA-256 verification and gzip/tar extraction. */
    suspend fun extractVerified(
        descriptor: Int,
        offset: Long,
        length: Long,
        expectedSha256: String,
        destination: String,
        expectedBytes: Long,
        replace: Boolean,
        progress: ProgressListener = ProgressListener { _, _ -> },
    ) {
        require(descriptor >= 0 && offset >= 0 && length > 0 && expectedBytes >= 0 && expectedSha256.length == 64)
        NativeCore.ensureLoaded()
        NativeCore.withTask { cancellation ->
            extractVerifiedNative(
                descriptor,
                offset,
                length,
                expectedSha256,
                destination,
                expectedBytes,
                replace,
                progress,
                cancellation,
            )
        }
    }

    /** Single-pass SnowLuma manifest tar.gz verification, extraction, and resume. */
    suspend fun extractManifestTar(
        descriptor: Int,
        offset: Long,
        length: Long,
        expectedArchiveSha256: String,
        manifestFilesJson: String,
        destination: String,
        expectedUnpackedBytes: Long,
        progress: ManifestProgressListener = ManifestProgressListener { _, _, _ -> },
    ) {
        require(descriptor >= 0 && offset >= 0 && length > 0 && expectedUnpackedBytes >= 0 && expectedArchiveSha256.length == 64)
        NativeCore.ensureLoaded()
        NativeCore.withTask { cancellation ->
            extractManifestTarNative(
                descriptor,
                offset,
                length,
                expectedArchiveSha256,
                manifestFilesJson,
                destination,
                expectedUnpackedBytes,
                progress,
                cancellation,
            )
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

    @JvmStatic
    private external fun extractVerifiedNative(
        descriptor: Int,
        offset: Long,
        length: Long,
        expectedSha256: String,
        destination: String,
        expectedBytes: Long,
        replace: Boolean,
        progress: ProgressListener,
        cancellation: Long,
    )

    @JvmStatic
    private external fun extractManifestTarNative(
        descriptor: Int,
        offset: Long,
        length: Long,
        expectedArchiveSha256: String,
        manifestFilesJson: String,
        destination: String,
        expectedUnpackedBytes: Long,
        progress: ManifestProgressListener,
        cancellation: Long,
    )
}
