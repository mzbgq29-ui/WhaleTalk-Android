package io.astrbot.android

import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.astrbot.android.core.BackupLimits
import io.astrbot.android.core.NativeFiles
import io.astrbot.android.core.SharedBackupPolicy
import io.astrbot.android.runtime.BackupRepository
import io.astrbot.android.runtime.DurableFiles
import io.astrbot.android.runtime.RuntimeVersions
import io.astrbot.android.runtime.UpgradeSnapshot
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.nio.file.Files
import java.util.UUID

/** Real JNI snapshots and disk states left by interrupted restores; no runtime or QQ account. */
@RunWith(AndroidJUnit4::class)
class BackupRecoveryInstrumentedTest {
    private val versions = RuntimeVersions(mapOf("AstrBot" to "fixture"), "backup-recovery-fixture")

    @Test fun upgradeKeepsOriginalFilesAndRecoversFromInterruptedStaging() = runBlocking {
        withFixture { files ->
            val config = File(files, "persistent/astrbot/data/cmd_config.json")
            config.parentFile!!.mkdirs()
            config.writeText("""{"owner":"old","version":"1.9.10"}""")
            val untouched = listOf("data_v4.db", "plugin_data/memory.db", "knowledge_base/index", "plugins/custom/main.py",
                "plugin_data/astrbot_plugin_whaletalk_workbench/tasks.json").map { path ->
                File(config.parentFile, path).apply { parentFile!!.mkdirs(); writeText("原始数据") }
            }
            assertTrue(runCatching { UpgradeSnapshot.save(files, 0L) }.isFailure)
            assertFalse(File(files, "manager/before-2.0").exists())
            File(files, "manager/before-2.0.staging").apply { mkdirs(); File(this, "partial").writeText("pending") }
            UpgradeSnapshot.save(files)
            val saved = File(files, "manager/before-2.0/cmd_config.json")
            assertEquals(config.readText(), saved.readText())
            config.writeText("{}")
            UpgradeSnapshot.save(files)
            assertEquals("old", JSONObject(saved.readText()).getString("owner"))
            assertEquals("{}", config.readText())
            untouched.forEach { assertEquals("原始数据", it.readText()) }
        }
    }

    @Test fun recoveryReplaysEveryRestoreAndRollbackRenameBoundary() = runBlocking {
        val images = listOf("prepared-before-switch", "prepared-old-moved", "prepared-new-moved", "switched",
            "rolling-back-before-delete", "rolling-back-after-delete", "rolling-back-after-rename", "committed")
        for (image in images) withFixture { files ->
            val persistent = File(files, "persistent").apply { mkdir() }
            val state = File(persistent, "state").apply { writeText("snapshot") }
            val repository = BackupRepository(files)
            val snapshot = repository.create(versions)
            state.writeText("current before restore")
            repository.beginRestore(snapshot.id, versions)
            val previous = File(files, ".restore-previous")
            val staging = File(files, ".restore-staging")
            when (image) {
                "prepared-before-switch" -> {
                    DurableFiles.delete(persistent)
                    DurableFiles.move(previous, persistent)
                    NativeFiles.copyTree(File(files, "backups/${snapshot.id}/data"), staging)
                }
                "prepared-old-moved" -> {
                    DurableFiles.delete(persistent)
                    NativeFiles.copyTree(File(files, "backups/${snapshot.id}/data"), staging)
                }
                "rolling-back-after-delete" -> DurableFiles.delete(persistent)
                "rolling-back-after-rename" -> {
                    DurableFiles.delete(persistent)
                    DurableFiles.move(previous, persistent)
                }
            }
            val phase = when {
                image.startsWith("prepared-") -> "prepared"
                image.startsWith("rolling-back-") -> "rolling-back"
                else -> image
            }
            writeJournal(files, snapshot.id, phase)

            val reopened = BackupRepository(files)
            assertNotNull(image, reopened.recover())
            assertEquals(image, if (image == "committed") "snapshot" else "current before restore", state.readText())
            assertFalse(image, reopened.hasPendingRestore)
            assertFalse(image, previous.exists())
            assertFalse(image, staging.exists())
            assertNull(image, BackupRepository(files).recover())
        }
    }

    @Test fun rollbackIsDurableBeforeADeletionFailureAndCanBeRetried() = runBlocking {
        withFixture { files ->
            val persistent = File(files, "persistent").apply { mkdir() }
            val state = File(persistent, "state").apply { writeText("snapshot") }
            val repository = BackupRepository(files)
            val snapshot = repository.create(versions)
            state.writeText("current before restore")
            repository.beginRestore(snapshot.id, versions)
            // The existing operations directory remains writable, but removing persistent
            // from files now fails. This observes the journal at the first destructive step.
            Os.chmod(files.path, READ_ONLY_DIRECTORY)
            try {
                expectFailure { repository.recover() }
                assertEquals("rolling-back", readJournal(files).getString("phase"))
                assertEquals("current before restore", File(files, ".restore-previous/state").readText())
            } finally {
                Os.chmod(files.path, OWNER_DIRECTORY)
            }
            assertNotNull(BackupRepository(files).recover())
            assertEquals("current before restore", state.readText())
            assertFalse(BackupRepository(files).hasPendingRestore)
        }
    }

    @Test fun missingOrLinkedPreviousTreeDoesNotGainRollbackReplayPermission() = runBlocking {
        for (linked in listOf(false, true)) withFixture { files ->
            val persistent = File(files, "persistent").apply { mkdir() }
            val state = File(persistent, "state").apply { writeText("snapshot") }
            val repository = BackupRepository(files)
            val snapshot = repository.create(versions)
            state.writeText("current before restore")
            repository.beginRestore(snapshot.id, versions)
            val previous = File(files, ".restore-previous")
            DurableFiles.delete(previous)
            val outside = File(files, "untouched").apply { mkdir() }
            File(outside, "sentinel").writeText("preserve")
            Os.chmod(outside.path, READ_ONLY_DIRECTORY)
            if (linked) Os.symlink(outside.path, previous.path)

            expectFailure { BackupRepository(files).recover() }
            assertEquals("switched", readJournal(files).getString("phase"))
            assertEquals("snapshot", state.readText())
            assertEquals("preserve", File(outside, "sentinel").readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(outside))
            assertTrue(repository.hasPendingRestore)
        }
    }

    @Test fun sharedRestoreRejectsLinkedAncestorsBeforeDeletingOrChmoddingTheirTargets() = runBlocking {
        for (insidePersistent in listOf(false, true)) withFixture { files ->
            val persistent = sharedTree(File(files, "persistent"), "current")
            DurableFiles.delete(File(persistent, "home"))
            val home = File(if (insidePersistent) persistent else files, "other-home").apply { mkdir() }
            val config = File(home, ".config").apply { mkdir() }
            val qq = File(config, "QQ").apply { mkdir() }
            File(qq, "sentinel").writeText("must survive rejected restore")
            Os.chmod(home.path, READ_ONLY_DIRECTORY)
            Os.chmod(config.path, READ_ONLY_DIRECTORY)
            Os.symlink(home.path, File(persistent, "home").path)
            val repository = BackupRepository(files)
            val before = repository.create(versions, "before-restore")
            val original = NativeFiles.scan(persistent, NativeFiles.LOCAL)
            val source = sharedTree(File(files, "import"), "imported")
            val expected = NativeFiles.scan(source, NativeFiles.SHARED)

            expectFailure {
                repository.beginPortableRestore(before.id, versions, source, SharedBackupPolicy.SCOPES) {
                    check(NativeFiles.scan(it, NativeFiles.SHARED) == expected)
                }
            }
            assertEquals(original, NativeFiles.scan(persistent, NativeFiles.LOCAL))
            assertEquals("must survive rejected restore", File(qq, "sentinel").readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(home))
            assertEquals(READ_ONLY_DIRECTORY, mode(config))
            assertFalse(repository.hasPendingRestore)
            assertFalse(File(files, ".restore-staging").exists())
        }
    }

    @Test fun sharedRestoreRestoresAllParentModesBeforeValidationAndCommit() = runBlocking {
        withFixture { files ->
            val persistent = sharedTree(File(files, "persistent"), "current")
            val parents = listOf(persistent, File(persistent, "home"), File(persistent, "home/.config"))
            parents.forEach { Os.chmod(it.path, READ_ONLY_DIRECTORY) }
            val repository = BackupRepository(files)
            val before = repository.create(versions, "before-restore")
            val source = sharedTree(File(files, "import"), "imported")
            val expected = NativeFiles.scan(source, NativeFiles.SHARED)
            repository.beginPortableRestore(before.id, versions, source, SharedBackupPolicy.SCOPES) { candidate ->
                if (candidate != source) {
                    for (relative in listOf("", "home", "home/.config")) {
                        assertEquals(READ_ONLY_DIRECTORY, mode(File(candidate, relative)))
                    }
                }
                check(NativeFiles.scan(candidate, NativeFiles.SHARED) == expected)
            }
            repository.commitRestore()
            parents.forEach { assertEquals(READ_ONLY_DIRECTORY, mode(it)) }
            assertEquals("imported", File(persistent, "home/.config/QQ/state").readText())
            assertFalse(repository.hasPendingRestore)
        }
    }

    @Test fun failedPortableCopyCleansReadOnlyStagingAndPreservesLiveModes() = runBlocking {
        withFixture { files ->
            val persistent = sharedTree(File(files, "persistent"), "current")
            val parents = listOf(persistent, File(persistent, "home"), File(persistent, "home/.config"))
            parents.forEach { Os.chmod(it.path, READ_ONLY_DIRECTORY) }
            val repository = BackupRepository(files)
            val before = repository.create(versions, "before-restore")
            val source = sharedTree(File(files, "import"), "imported")
            val original = NativeFiles.scan(persistent, NativeFiles.LOCAL)
            // A missing final scope fails in the real native copy after earlier scopes
            // were replaced and all nested parents temporarily became writable.
            expectFailure {
                repository.beginPortableRestore(before.id, versions, source,
                    SharedBackupPolicy.SCOPES + "home/.config/missing") {
                    NativeFiles.scan(it, NativeFiles.SHARED)
                }
            }
            assertEquals(original, NativeFiles.scan(persistent, NativeFiles.LOCAL))
            parents.forEach { assertEquals(READ_ONLY_DIRECTORY, mode(it)) }
            assertFalse(repository.hasPendingRestore)
            assertFalse(File(files, ".restore-staging").exists())
        }
    }

    @Test fun readOnlyGuestTreesCanBeCommittedRolledBackDeletedAndCleanedWithoutFollowingLinks() = runBlocking {
        withFixture { files ->
            val persistent = File(files, "persistent").apply { mkdir() }
            val directory = File(persistent, "readonly").apply { mkdir() }
            val state = File(directory, "state").apply { writeText("snapshot") }
            Os.chmod(directory.path, READ_ONLY_DIRECTORY)
            val outside = File(files, "untouched").apply { mkdir() }
            File(outside, "sentinel").writeText("preserve")
            Os.chmod(outside.path, READ_ONLY_DIRECTORY)
            Os.symlink(outside.path, File(persistent, "outside-link").path)
            val repository = BackupRepository(files)
            val snapshot = repository.create(versions)
            state.writeText("before commit")
            repository.beginRestore(snapshot.id, versions)
            repository.commitRestore()
            assertEquals("snapshot", state.readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(directory))

            state.writeText("before rollback")
            repository.beginRestore(snapshot.id, versions)
            repository.recover()
            assertEquals("before rollback", state.readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(directory))
            assertEquals(READ_ONLY_DIRECTORY, mode(File(files, "backups/${snapshot.id}/data/readonly")))
            repository.delete(snapshot.id)
            assertTrue(repository.list().isEmpty())

            // Crash/cancellation leftovers exercise the same cleanup used after failed copies.
            NativeFiles.copyTree(persistent, File(files, ".restore-staging"))
            val creating = File(files, "backups/.creating-${UUID.randomUUID()}").apply { mkdir() }
            NativeFiles.copyTree(persistent, File(creating, "data"))
            BackupRepository(files).recover()
            assertFalse(File(files, ".restore-staging").exists())
            assertFalse(creating.exists())
            assertEquals("preserve", File(outside, "sentinel").readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(outside))
            assertFalse(repository.hasPendingRestore)
        }
    }

    @Test fun failedSnapshotVerificationRemovesTheReadOnlyCopiedTree() = runBlocking {
        withFixture { files ->
            val persistent = File(files, "persistent").apply { mkdir() }
            val directory = File(persistent, "readonly").apply { mkdir() }
            val state = File(directory, "state").apply { writeText("before scan") }
            Os.chmod(directory.path, READ_ONLY_DIRECTORY)
            // Capacity is evaluated after the original scan and before the real JNI
            // copy. Change the source here to fail verification deterministically.
            val repository = BackupRepository(files, limits = {
                state.writeText("changed after scan")
                BackupLimits()
            })
            expectFailure { repository.create(versions, "before-update") }
            assertFalse(repository.hasPendingCleanup)
            assertTrue(repository.list().isEmpty())
            assertEquals("changed after scan", state.readText())
            assertEquals(READ_ONLY_DIRECTORY, mode(directory))
        }
    }

    private fun sharedTree(root: File, value: String): File {
        root.mkdir()
        for (scope in SharedBackupPolicy.SCOPES) {
            val directory = File(root, scope).apply { mkdirs() }
            File(directory, "state").writeText(value)
        }
        return root
    }

    private fun mode(file: File) = Os.lstat(file.path).st_mode and 511

    private fun writeJournal(files: File, id: String, phase: String) = DurableFiles.write(
        File(files, "operations/restore.json"), JSONObject().put("schema", 1).put("id", id).put("phase", phase),
    )

    private fun readJournal(files: File) = requireNotNull(DurableFiles.read(File(files, "operations/restore.json")))

    private suspend fun expectFailure(block: suspend () -> Unit): Throwable {
        val failure = runCatching { block() }.exceptionOrNull()
        assertNotNull("Operation unexpectedly accepted the invalid/interrupted fixture", failure)
        return requireNotNull(failure)
    }

    private suspend fun withFixture(block: suspend (File) -> Unit) {
        val files = Files.createTempDirectory(
            InstrumentationRegistry.getInstrumentation().targetContext.cacheDir.toPath(), "backup-recovery-",
        ).toFile()
        try { block(files) } finally { DurableFiles.delete(files, writableGuestDirectories = true) }
    }

    private companion object {
        const val READ_ONLY_DIRECTORY = 320 // 0500: traversable and readable, not writable.
        const val OWNER_DIRECTORY = 448 // 0700.
    }
}
