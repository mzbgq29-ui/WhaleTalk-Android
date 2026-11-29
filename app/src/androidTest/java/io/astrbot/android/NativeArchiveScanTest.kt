package io.astrbot.android

import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.astrbot.android.core.NativeFiles
import io.astrbot.android.core.SharedBackupPolicy
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.Path
import java.nio.file.Paths
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import java.security.MessageDigest

/** Compares the Android JNI implementation with the previous Java NIO scan contract. */
@RunWith(AndroidJUnit4::class)
class NativeArchiveScanTest {
    private data class Record(
        val name: String, val kind: String, val bytes: Long = 0, val hash: String = "",
        val executable: Boolean = false, val target: String = "",
    )

    @Test fun portableAndSharedScansMatchJavaMetadataHashesAndPolicies() = runBlocking {
        val temporary = temporaryDirectory()
        try {
            val source = File(temporary, "source").apply { mkdir() }
            fun file(name: String, bytes: ByteArray = "fixture".toByteArray()) = File(source, name).apply {
                parentFile!!.mkdirs(); writeBytes(bytes)
            }
            file("astrbot/data/config.json")
            val executable = file("astrbot/plugins/run.sh")
            Os.chmod(executable.path, 448)
            file("astrbot/data/large.bin", ByteArray(400_003) { (it * 17).toByte() })
            file("astrbot/data/empty.bin", ByteArray(0))
            // UTF-16 order differs from UTF-8 order for these two valid names.
            file("astrbot/data/\uE000.json")
            file("astrbot/data/\uD83D\uDC33.json")
            file("snowluma/config/account.json")
            file("home/.config/QQ/profile/state.json")
            file("home/.config/QQ/GPUCache/ignored.bin")
            file("home/.config/QQ/nt_data/pic/ignored.png")
            file("astrbot/data/cache/ignored.bin")
            file("astrbot/data/events.log")
            file("astrbot/data/core")
            file("astrbot/data/keep.log.json")
            Os.symlink("config.json", File(source, "astrbot/data/config-link").path)
            Os.symlink("../../snowluma/config", File(source, "astrbot/data/cross-scope").path)
            Os.symlink("../../outside", File(source, "astrbot/data/outside-link").path)

            for (mode in listOf(NativeFiles.PORTABLE, NativeFiles.SHARED)) {
                val actual = records(NativeFiles.scan(source, mode))
                assertEquals("Native scan mode $mode", reference(source, mode), actual)
                assertTrue(actual.first { it.name == "astrbot/plugins/run.sh" }.executable)
            }
        } finally {
            temporary.deleteRecursively()
        }
    }

    @Test fun absentScopesRemainExplicitDirectories() = runBlocking {
        val source = temporaryDirectory()
        try {
            assertEquals(
                listOf(Record("astrbot", "directory"), Record("snowluma", "directory")),
                records(NativeFiles.scan(source, NativeFiles.PORTABLE)),
            )
        } finally {
            source.deleteRecursively()
        }
    }

    @Test fun boundedScanBatchesPreserveResultsAcrossSeveralCallbacks() = runBlocking {
        val source = temporaryDirectory()
        try {
            val directory = File(source, "astrbot/data").apply { mkdirs() }
            repeat(1_301) { index ->
                File(directory, "%05d.json".format(index)).writeText("fixture-$index")
            }
            File(directory, "\uE000.json").writeText("private-use")
            File(directory, "\uD83D\uDC33.json").writeText("supplementary")
            for (mode in listOf(NativeFiles.LOCAL, NativeFiles.PORTABLE, NativeFiles.SHARED)) {
                val batches = mutableListOf<Int>()
                val actual = mutableListOf<Record>()
                NativeFiles.scanBatches(source, mode) { json ->
                    val batch = records(json)
                    assertTrue("Every JNI result must remain bounded", batch.size in 1..512)
                    batches += batch.size
                    actual += batch
                }
                assertTrue("Large scans must use several coarse callbacks", batches.size >= 3)
                assertEquals(records(NativeFiles.scan(source, mode)), actual)
                assertEquals(actual.sortedBy { it.name }, actual)
            }
        } finally {
            source.deleteRecursively()
        }
    }

    @Test fun batchConsumerFailureStopsNativeDeliveryAndPreservesTheJavaException() = runBlocking {
        val source = temporaryDirectory()
        try {
            val directory = File(source, "astrbot").apply { mkdir() }
            repeat(600) { File(directory, it.toString()).writeText("") }
            var callbacks = 0
            val failure = IllegalStateException("fixture batch failure")
            try {
                NativeFiles.scanBatches(source, NativeFiles.PORTABLE) {
                    callbacks++
                    throw failure
                }
                fail("Native delivery ignored the Java consumer exception")
            } catch (actual: IllegalStateException) {
                assertTrue("The original Java exception must cross JNI unchanged", actual === failure)
            }
            assertEquals(1, callbacks)
        } finally {
            source.deleteRecursively()
        }
    }

    @Test fun sharedScanRejectsSymlinkedScopeAncestor() = runBlocking {
        val temporary = temporaryDirectory()
        try {
            val source = File(temporary, "source").apply { mkdir() }
            val outside = File(temporary, "outside").apply { mkdir() }
            File(outside, ".config/QQ").mkdirs()
            File(outside, ".config/QQ/private.json").writeText("must not be read")
            Os.symlink(outside.path, File(source, "home").path)
            try {
                NativeFiles.scan(source, NativeFiles.SHARED)
                fail("A symlinked QQ ancestor escaped the declared source tree")
            } catch (_: IOException) {
                // The native kernel refuses to traverse outside the private backup root.
            }
        } finally {
            temporary.deleteRecursively()
        }
    }

    private fun temporaryDirectory(): File = Files.createTempDirectory(
        InstrumentationRegistry.getInstrumentation().targetContext.cacheDir.toPath(), "native-archive-scan-",
    ).toFile()

    private fun records(json: String): List<Record> = JSONArray(json).let { entries ->
        (0 until entries.length()).map { index ->
            val value = entries.getJSONObject(index)
            Record(value.getString("name"), value.getString("kind"), value.getLong("bytes"),
                value.getString("sha256"), value.getBoolean("executable"), value.getString("target"))
        }
    }

    private fun reference(root: File, mode: Int): List<Record> {
        val shared = mode == NativeFiles.SHARED
        val base = root.toPath()
        val entries = mutableListOf<Record>()
        val scopes = if (shared) SharedBackupPolicy.SCOPES else listOf("astrbot", "snowluma")
        for (scope in scopes) {
            val path = base.resolve(scope)
            if (!Files.exists(path, LinkOption.NOFOLLOW_LINKS)) {
                entries += Record(scope, "directory")
                continue
            }
            Files.walkFileTree(path, object : SimpleFileVisitor<Path>() {
                override fun preVisitDirectory(dir: Path, attrs: BasicFileAttributes): FileVisitResult {
                    val name = base.relativize(dir).toString()
                    if (shared && SharedBackupPolicy.excluded(name)) return FileVisitResult.SKIP_SUBTREE
                    entries += Record(name, "directory")
                    return FileVisitResult.CONTINUE
                }

                override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult {
                    val name = base.relativize(file).toString()
                    if (shared && !SharedBackupPolicy.retain(name)) return FileVisitResult.CONTINUE
                    if (attrs.isSymbolicLink) {
                        val target = Files.readSymbolicLink(file).toString()
                        if (!shared || validSharedLink(name, target)) entries += Record(name, "symlink", target = target)
                    } else {
                        check(attrs.isRegularFile)
                        val digest = MessageDigest.getInstance("SHA-256")
                        file.toFile().inputStream().use { input ->
                            val buffer = ByteArray(16 * 1024)
                            while (true) {
                                val size = input.read(buffer)
                                if (size < 0) break
                                digest.update(buffer, 0, size)
                            }
                        }
                        entries += Record(name, "file", attrs.size(),
                            digest.digest().joinToString("") { "%02x".format(it) },
                            Os.lstat(file.toString()).st_mode and 64 != 0)
                    }
                    return FileVisitResult.CONTINUE
                }
            })
        }
        return entries.sortedBy { it.name }
    }

    private fun validSharedLink(name: String, target: String): Boolean {
        if (target.length !in 1..1024 || target.startsWith('/') || target.any { it == '\\' || it.code < 32 }) return false
        val relative = Paths.get(target)
        if (target != "." && relative.normalize().toString() != target) return false
        val resolved = Paths.get(name).parent.resolve(relative).normalize().toString()
        return SharedBackupPolicy.SCOPES.any { resolved == it || resolved.startsWith("$it/") }
    }
}
