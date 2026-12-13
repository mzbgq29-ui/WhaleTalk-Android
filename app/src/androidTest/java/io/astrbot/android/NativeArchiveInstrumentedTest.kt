// SPDX-License-Identifier: MIT
package io.astrbot.android

import android.os.ParcelFileDescriptor
import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.astrbot.android.core.NativeArchive
import io.astrbot.android.runtime.DurableFiles
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.apache.commons.compress.archivers.tar.TarArchiveEntry
import org.apache.commons.compress.archivers.tar.TarArchiveOutputStream
import org.apache.commons.compress.archivers.tar.TarConstants
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicInteger
import java.util.zip.GZIPOutputStream

/** These run inside Android and invoke the packaged JNI library, rather than a host substitute. */
@RunWith(AndroidJUnit4::class)
class NativeArchiveInstrumentedTest {
    private fun hash(bytes: ByteArray) = java.security.MessageDigest.getInstance("SHA-256")
        .digest(bytes).joinToString("") { "%02x".format(it) }

    @Test fun verifiedAssetRegionIncludesExactlyTheArchiveAndResumesOnlyKnownFiles() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val content = "test-data".toByteArray()
            val bytes = archive { regular("node", content) }
            val source = File(temporary, "region.bin").apply { writeBytes(byteArrayOf(1) + bytes + byteArrayOf(2)) }
            val files = org.json.JSONObject().put("node", org.json.JSONObject()
                .put("sha256", hash(content)).put("bytes", content.size)).toString()
            ParcelFileDescriptor.open(source, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
                val size = content.size.toLong()
                val length = bytes.size.toLong()
                NativeArchive.extractVerified(descriptor.fd, 1, length, hash(bytes), root.path, size, false)
                assertArrayEquals(content, File(root, "node").readBytes())
                rejected { NativeArchive.extractVerified(descriptor.fd, 1, length, "0".repeat(64), root.path, size, false) }
                var last = 0L
                NativeArchive.extractManifestTar(descriptor.fd, 1, length, hash(bytes), files, root.path, size) { name, written, total ->
                    assertEquals("node", name)
                    assertEquals(size, total)
                    last = written
                }
                assertEquals(size, last)
                assertEquals(448, Os.stat(File(root, "node").path).st_mode and 511)
                File(root, "extra").writeText("stale")
                rejected { NativeArchive.extractManifestTar(descriptor.fd, 1, length, hash(bytes), files, root.path, size) }
            }
        }
    }

    @Test fun boundedDescriptorExtractsContentPermissionsAndTimestamp() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val content = "鲸语\uD83D\uDC33".repeat(40_000).toByteArray()
            val modified = 1_600_000_000_000L
            val bytes = archive {
                directory("./")
                regular("usr/data/state", content, mode = 416, modified = modified)
            }
            val prefix = ByteArray(137) { 0x5a.toByte() }
            val source = File(temporary, "region.bin").apply {
                outputStream().use { output ->
                    output.write(prefix)
                    output.write(bytes)
                    output.write(ByteArray(89) { 0x7f.toByte() })
                }
            }
            ParcelFileDescriptor.open(source, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
                NativeArchive.extract(descriptor.fd, prefix.size.toLong(), bytes.size.toLong(),
                    root.path, content.size.toLong(), replace = false)
                // Native code owns a duplicate, never the Android caller's descriptor.
                assertTrue(descriptor.fileDescriptor.valid())
            }
            val restored = File(root, "usr/data/state")
            assertArrayEquals(content, restored.readBytes())
            assertEquals(416, Os.stat(restored.path).st_mode and 511)
            assertEquals(modified, restored.lastModified())
        }
    }

    @Test fun deferredLinksRemainInsideGuestAndHardLinksAreCopied() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val bytes = archive {
                // Links deliberately precede their targets in the source archive.
                link("usr/current", "data/state", symbolic = true)
                link("root-current", "/usr/data/state", symbolic = true)
                link("copied-state", "usr/data/state", symbolic = false)
                regular("usr/data/state", "fixture".toByteArray(), mode = 448)
            }
            extract(temporary, root, bytes, 7)
            assertEquals("fixture", File(root, "usr/current").readText())
            assertEquals("fixture", File(root, "root-current").readText())
            assertFalse(Files.readSymbolicLink(File(root, "root-current").toPath()).isAbsolute)
            assertEquals("fixture", File(root, "copied-state").readText())
            assertFalse(Files.isSymbolicLink(File(root, "copied-state").toPath()))
            assertNotEquals("Android guest hard links must use independent copied files",
                Os.stat(File(root, "usr/data/state").path).st_ino,
                Os.stat(File(root, "copied-state").path).st_ino)
            assertEquals(448, Os.stat(File(root, "copied-state").path).st_mode and 511)
        }
    }

    @Test fun overlayReplacesLeafLinkWithoutWritingItsOutsideTarget() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val retained = File(temporary, "outside.txt").apply { writeText("retained") }
            val leaf = File(root, "replace.txt")
            Os.symlink(retained.path, leaf.path)
            extract(temporary, root, archive { regular("replace.txt", "overlay".toByteArray()) },
                7, replace = true)
            assertFalse(Files.isSymbolicLink(leaf.toPath()))
            assertEquals("overlay", leaf.readText())
            assertEquals("retained", retained.readText())
        }
    }

    @Test fun traversalAndOutsideParentsAreRejectedBeforeOutsideWrites() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val escaped = File(temporary, "escaped.txt")
            rejected {
                extract(temporary, root,
                    archive { regular("../escaped.txt", "bad".toByteArray()) }, 3)
            }
            assertFalse(escaped.exists())
            val outside = File(temporary, "outside").apply { mkdir() }
            Os.symlink(outside.path, File(root, "redirect").path)
            rejected {
                extract(temporary, root,
                    archive { regular("redirect/forbidden.txt", "bad".toByteArray()) },
                    3, replace = true)
            }
            assertFalse(File(outside, "forbidden.txt").exists())
            rejected {
                extract(temporary, root,
                    archive { link("unsafe-link", "../../escaped.txt", symbolic = true) }, 0)
            }
            assertFalse(Files.exists(File(root, "unsafe-link").toPath(),
                java.nio.file.LinkOption.NOFOLLOW_LINKS))
        }
    }

    @Test fun gzipDamageAndExtractionSizeLimitsAreRejected() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val valid = archive { regular("state", "fixture".toByteArray()) }
            rejected { extract(temporary, root, valid.copyOf(valid.size - 5), 7) }
            val damaged = valid.copyOf()
            damaged[damaged.size - 8] = (damaged[damaged.size - 8].toInt() xor 1).toByte()
            rejected { extract(temporary, root, damaged, 7) }

            // A header alone exercises the 1 GiB per-file limit without allocating that data.
            val header = ByteArray(512)
            TarArchiveEntry("oversized").apply {
                size = 1024L * 1024 * 1024 + 1
                mode = 384
                writeEntryHeader(header)
            }
            val huge = ByteArrayOutputStream().also { output ->
                GZIPOutputStream(output).use { gzip ->
                    gzip.write(header)
                    gzip.write(ByteArray(1024))
                }
            }.toByteArray()
            rejected { extract(temporary, root, huge, 2L * 1024 * 1024 * 1024) }
            assertFalse(File(root, "oversized").exists())

            val beyondTotal = archive { regular("beyond-total", ByteArray(1024 * 1024 + 1)) }
            rejected { extract(temporary, root, beyondTotal, 0) }
            assertFalse(File(root, "beyond-total").exists())
        }
    }

    @Test fun coroutineCancellationStopsTheNativeEntryLoop() = runBlocking<Unit> {
        sandbox { temporary, root ->
            val bytes = archive {
                repeat(1_000) { regular("entry-${it.toString().padStart(4, '0')}", byteArrayOf()) }
            }
            val events = AtomicInteger()
            lateinit var task: Job
            task = launch(start = CoroutineStart.LAZY) {
                extract(temporary, root, bytes, 0, progress = NativeArchive.ProgressListener { entries, links ->
                    if (links < 0 && entries >= 500) {
                        events.incrementAndGet()
                        task.cancel()
                    }
                })
            }
            task.start()
            task.join()
            assertTrue(task.isCancelled)
            assertEquals(1, events.get())
            assertFalse("The cancelled Rust operation must not finish extracting the archive",
                File(root, "entry-0999").exists())
        }
    }

    private suspend fun sandbox(block: suspend (File, File) -> Unit) {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val temporary = Files.createTempDirectory(cache.toPath(), "native-archive-").toFile()
        try {
            val root = File(temporary, "guest").apply { check(mkdir()) }
            block(temporary, root)
        } finally {
            DurableFiles.delete(temporary, writableGuestDirectories = true)
        }
    }

    private suspend fun extract(
        temporary: File,
        root: File,
        bytes: ByteArray,
        expected: Long,
        replace: Boolean = false,
        progress: NativeArchive.ProgressListener = NativeArchive.ProgressListener { _, _ -> },
    ) {
        val source = File(temporary, "fixture.tar.gz").apply { writeBytes(bytes) }
        ParcelFileDescriptor.open(source, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
            NativeArchive.extract(descriptor.fd, 0, source.length(), root.path, expected, replace, progress)
        }
    }

    private suspend fun rejected(block: suspend () -> Unit) {
        var rejected = false
        try { block() } catch (_: Exception) { rejected = true }
        assertTrue("Unsafe or damaged archive was accepted", rejected)
    }

    private fun archive(entries: TarArchiveOutputStream.() -> Unit): ByteArray {
        val output = ByteArrayOutputStream()
        TarArchiveOutputStream(GZIPOutputStream(output)).use { tar -> tar.entries() }
        return output.toByteArray()
    }

    private fun TarArchiveOutputStream.directory(name: String) {
        putArchiveEntry(TarArchiveEntry(name, TarConstants.LF_DIR))
        closeArchiveEntry()
    }

    private fun TarArchiveOutputStream.regular(
        name: String,
        bytes: ByteArray,
        mode: Int = 384,
        modified: Long = 1_600_000_000_000L,
    ) {
        putArchiveEntry(TarArchiveEntry(name).apply {
            size = bytes.size.toLong()
            this.mode = mode
            setModTime(modified)
        })
        write(bytes)
        closeArchiveEntry()
    }

    private fun TarArchiveOutputStream.link(name: String, target: String, symbolic: Boolean) {
        putArchiveEntry(TarArchiveEntry(name,
            if (symbolic) TarConstants.LF_SYMLINK else TarConstants.LF_LINK).apply { linkName = target })
        closeArchiveEntry()
    }
}
