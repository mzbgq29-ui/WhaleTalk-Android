package io.astrbot.android.runtime

import android.content.Context
import android.os.ParcelFileDescriptor
import io.astrbot.android.AppText
import io.astrbot.android.R
import io.astrbot.android.core.NativeArchive
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream

/** APK assets are read directly from their bounded file region by the Rust extractor. */
internal object RuntimeArchiveExtractor {
    /** Single-pass Rust SHA-256 verification and tar.gz extraction directly from APK asset fd. */
    suspend fun extractAssetVerified(
        context: Context,
        asset: String,
        expectedSha256: String,
        staging: File,
        expectedBytes: Long,
        progress: (String) -> Unit = {},
        replace: Boolean = false,
        entriesText: Int = R.string.ui_extracting_ubuntu_entries,
    ) = withContext(Dispatchers.IO) {
        context.assets.openFd(asset).use { source ->
            NativeArchive.extractVerified(
                source.parcelFileDescriptor.fd,
                source.startOffset,
                source.declaredLength,
                expectedSha256,
                staging.path,
                expectedBytes,
                replace,
            ) { entries, links ->
                progress(if (links >= 0) AppText.get(R.string.ui_preparing_ubuntu_links_entries, links)
                    else AppText.get(entriesText, entries))
            }
        }
    }

    /** Streaming fixtures/imports use the same native engine after a cancellable spool. */
    suspend fun extract(
        raw: InputStream,
        staging: File,
        expectedBytes: Long,
        progress: (String) -> Unit = {},
        replace: Boolean = false,
        entriesText: Int = R.string.ui_extracting_ubuntu_entries,
    ) = withContext(Dispatchers.IO) {
        val source = File.createTempFile("runtime-source-", ".tar.gz", staging.parentFile)
        try {
            raw.use { input ->
                FileOutputStream(source).use { output ->
                    val buffer = ByteArray(128 * 1024)
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val count = input.read(buffer)
                        if (count < 0) break
                        if (count > 0) output.write(buffer, 0, count)
                    }
                }
            }
            ParcelFileDescriptor.open(source, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
                extractDescriptor(descriptor.fd, 0, source.length(), staging, expectedBytes,
                    progress, replace, entriesText)
            }
        } finally {
            check(source.delete() || !source.exists()) { "Cannot remove temporary runtime archive" }
        }
    }

    private suspend fun extractDescriptor(
        descriptor: Int,
        offset: Long,
        length: Long,
        staging: File,
        expectedBytes: Long,
        progress: (String) -> Unit,
        replace: Boolean,
        entriesText: Int,
    ) {
        NativeArchive.extract(descriptor, offset, length, staging.path, expectedBytes, replace) { entries, links ->
            progress(if (links >= 0) AppText.get(R.string.ui_preparing_ubuntu_links_entries, links)
                else AppText.get(entriesText, entries))
        }
    }
}
