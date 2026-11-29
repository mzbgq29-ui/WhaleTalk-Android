package io.astrbot.android

import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.astrbot.android.core.NativeFiles
import io.astrbot.android.runtime.BackupRepository
import io.astrbot.android.runtime.RuntimeVersions
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.RandomAccessFile
import java.nio.file.Files

/** Real Android JNI/SELinux/filesystem coverage, including the unchanged restore journal. */
@RunWith(AndroidJUnit4::class)
class NativeFilesInstrumentedTest {
    @Test fun copyPreservesContentPermissionsAndSymlinks() = runBlocking {
        val temporary = temporaryDirectory()
        try {
            val source = File(temporary, "source").apply { mkdir() }
            val directory = File(source, "nested").apply { mkdir() }
            val file = File(directory, "脚本.bin")
            val bytes = ByteArray(400_013) { (it * 31).toByte() }
            file.writeBytes(bytes)
            Os.chmod(file.path, 489) // 0751, including owner execute.
            Os.chmod(directory.path, 488) // 0750.
            Os.symlink("脚本.bin", File(directory, "relative-link").path)
            Os.symlink("/guest/absolute/path", File(source, "guest-link").path)
            val before = NativeFiles.scan(source, NativeFiles.LOCAL)
            val destination = File(temporary, "copied")
            NativeFiles.copyTree(source, destination)
            assertEquals(before, NativeFiles.scan(destination, NativeFiles.LOCAL))
            assertTrue(bytes.contentEquals(File(destination, "nested/脚本.bin").readBytes()))
            assertEquals(489, Os.lstat(File(destination, "nested/脚本.bin").path).st_mode and 511)
            assertEquals(488, Os.lstat(File(destination, "nested").path).st_mode and 511)
            assertEquals("/guest/absolute/path", Files.readSymbolicLink(File(destination, "guest-link").toPath()).toString())
        } finally {
            temporary.deleteRecursively()
        }
    }

    @Test fun snapshotRestoreRollbackAndCommitUseTheNativeTreeKernel() = runBlocking {
        val temporary = temporaryDirectory()
        try {
            val persistent = File(temporary, "persistent").apply { mkdir() }
            val data = File(persistent, "astrbot/data").apply { mkdirs() }
            val file = File(data, "state.json").apply { writeText("original") }
            Os.chmod(file.path, 416) // 0640.
            Os.symlink("state.json", File(data, "state-link").path)
            val repository = BackupRepository(temporary)
            val versions = RuntimeVersions(mapOf("AstrBot" to "fixture"), "native-kernel-fixture")
            val snapshot = repository.create(versions)
            assertEquals(1, repository.list().size)

            file.writeText("current data before restore")
            repository.beginRestore(snapshot.id, versions)
            assertTrue(repository.hasPendingRestore)
            assertEquals("original", File(persistent, "astrbot/data/state.json").readText())
            assertNotNull(repository.recover())
            assertFalse(repository.hasPendingRestore)
            assertEquals("current data before restore", File(persistent, "astrbot/data/state.json").readText())

            repository.beginRestore(snapshot.id, versions)
            repository.commitRestore()
            assertFalse(repository.hasPendingRestore)
            assertEquals("original", File(persistent, "astrbot/data/state-link").readText())
            assertEquals(416, Os.lstat(File(persistent, "astrbot/data/state.json").path).st_mode and 511)
            assertFalse(File(temporary, ".restore-previous").exists())
            assertFalse(File(temporary, ".restore-staging").exists())
        } finally {
            temporary.deleteRecursively()
        }
    }

    @Test fun cancellingACopyStopsTheNativeLoopBeforeItCopiesTheWholeFile() = runBlocking {
        val temporary = temporaryDirectory()
        try {
            val source = File(temporary, "source").apply { mkdir() }
            val size = 512L * 1024 * 1024
            // Sparse source avoids allocating a half-gigabyte Java fixture or writing it twice.
            RandomAccessFile(File(source, "large.bin"), "rw").use { it.setLength(size) }
            val destination = File(temporary, "partial")
            val output = File(destination, "large.bin")
            val copying = async(Dispatchers.IO) { NativeFiles.copyTree(source, destination) }
            withTimeout(30_000) {
                // File growth proves that the native copy loop actually began. No timed sleep
                // determines when cancellation happens, and the remaining copy is much larger
                // than one native buffer.
                while (output.length() == 0L) {
                    if (copying.isCompleted) fail("Copy completed before native progress was observed")
                    yield()
                }
                copying.cancelAndJoin()
            }
            try {
                copying.await()
                fail("Native copy ignored coroutine cancellation")
            } catch (_: CancellationException) {
                assertTrue("Cancellation must interrupt native IO, not merely its Java result", output.length() in 1 until size)
            }
        } finally {
            temporary.deleteRecursively()
        }
    }

    private fun temporaryDirectory(): File = Files.createTempDirectory(
        InstrumentationRegistry.getInstrumentation().targetContext.cacheDir.toPath(), "native-files-",
    ).toFile()
}
