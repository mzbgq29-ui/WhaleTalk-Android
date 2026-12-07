package io.astrbot.android.runtime

import io.astrbot.android.checkLocalized
import io.astrbot.android.requireLocalized

import io.astrbot.android.AppText
import io.astrbot.android.R

import android.system.Os
import android.system.OsConstants
import android.util.AtomicFile
import io.astrbot.android.core.BackupCapacityPolicy
import io.astrbot.android.core.BackupLimits
import io.astrbot.android.core.SnapshotCapacity
import io.astrbot.android.core.NativeFiles
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.*
import java.util.UUID

data class BackupInfo(val id: String, val createdAt: Long, val kind: String, val bytes: Long,
                      val count: Int, val versions: Map<String, String>, val storedBytes: Long = bytes)

/** Local snapshots include account sessions. All mutations require the controller's maintenance gate. */
class BackupRepository(private val filesDir: File, private val protectedIds: () -> Set<String> = { emptySet() },
                       private val limits: () -> BackupLimits = { BackupLimits() }) {
    private val persistent = File(filesDir, "persistent")
    private val backups = File(filesDir, "backups")
    private val journal = AtomicFile(File(filesDir, "operations/restore.json"))
    private val retention = AtomicFile(File(filesDir, "operations/backup-retention.json"))
    private val staged = File(filesDir, ".restore-staging")
    private val previous = File(filesDir, ".restore-previous")
    val hasPendingRestore: Boolean get() = journal.baseFile.exists() || File(journal.baseFile.path + ".bak").exists()
    val hasPendingCleanup: Boolean get() = retention.baseFile.exists() || File(retention.baseFile.path + ".bak").exists() ||
        backups.listFiles().orEmpty().any { it.name.startsWith(".creating-") || it.name.startsWith(".deleting-") }

    private data class Entry(val name: String, val kind: String, val bytes: Long, val digest: String, val mode: Int, val target: String) {
        fun json() = JSONObject().put("name", name).put("kind", kind).put("bytes", bytes)
            .put("sha256", digest).put("mode", mode).put("target", target)
        companion object {
            fun parse(value: JSONObject) = Entry(value.getString("name"), value.getString("kind"), value.getLong("bytes"),
                value.getString("sha256"), value.getInt("mode"), value.getString("target"))
        }
    }

    suspend fun create(versions: RuntimeVersions, kind: String = "manual", preserveIds: Set<String> = emptySet()): BackupInfo = withContext(Dispatchers.IO) {
        require(kind in setOf("manual", "before-restore", "before-update"))
        requireLocalized(preserveIds.all(::validId)) { AppText.get(R.string.ui_invalid_backup_id) }
        checkLocalized(!hasPendingRestore && !hasPendingCleanup) { AppText.get(R.string.ui_a_restore_or_backup_cleanup_is_pending_resolve_its) }
        val entries = scan(persistent)
        val size = entries.sumOf { it.bytes }
        val id = UUID.randomUUID().toString()
        val manifest = JSONObject().put("schema", 1).put("id", id).put("createdAt", System.currentTimeMillis())
            .put("kind", kind).put("versions", versions.json()).put("bytes", size)
            .put("entries", JSONArray(entries.map { it.json() }))
        val metadataBytes = manifest.toString().toByteArray(Charsets.UTF_8).size.toLong()
        val remove = if (kind != "manual") capacityPlan(Math.addExact(size, metadataBytes), preserveIds) else emptyList()
        requireLocalized(filesDir.usableSpace >= size + metadataBytes + 64L * 1024 * 1024) { AppText.get(R.string.ui_insufficient_space_backup_requires_at_least_mb, (size + metadataBytes) / 1024 / 1024 + 64) }
        backups.mkdirs()
        val temporary = File(backups, ".creating-$id")
        check(temporary.mkdir())
        try {
            val tree = File(temporary, "data")
            copyTree(persistent, tree)
            checkLocalized(scan(tree) == entries) { AppText.get(R.string.ui_data_changed_during_backup_or_verification_failed_the_backup) }
            writeAtomic(File(temporary, "metadata.json"), manifest)
            syncDirectory(temporary)
            if (remove.isNotEmpty()) writeAtomic(retention.baseFile, JSONObject().put("schema", 1).put("newId", id)
                .put("remove", JSONArray(remove)).put("preserve", JSONArray((protectedIds() + preserveIds).toList())))
            move(temporary, File(backups, id))
            if (remove.isNotEmpty()) finishRetention()
            info(manifest, metadataBytes)
        } finally {
            if (temporary.exists() && !retention.baseFile.exists() && !File(retention.baseFile.path + ".bak").exists()) deleteTree(temporary)
        }
    }

    fun list(): List<BackupInfo> = backups.listFiles().orEmpty().filter { validId(it.name) && it.isDirectory }
        .mapNotNull { runCatching { info(readMetadata(it), File(it, "metadata.json").length()) }.getOrNull() }.sortedByDescending { it.createdAt }

    /** Cheap preflight before stopping services; create checks again with the exact payload and index. */
    fun checkAutomaticCapacity(nextBytes: Long = 1, preserveIds: Set<String> = emptySet()) {
        capacityPlan(nextBytes, preserveIds)
    }

    private fun capacityPlan(nextBytes: Long, preserveIds: Set<String>): List<String> {
        val existing = list()
        checkLocalized(existing.all { it.kind in setOf("manual", "before-update", "before-restore") }) { AppText.get(R.string.ui_unrecognized_backup_type_all_backups_are_preserved) }
        checkLocalized(existing.size == backups.listFiles().orEmpty().count { validId(it.name) && it.isDirectory }) {
            AppText.get(R.string.ui_a_backup_record_is_unreadable_all_backups_are_preserved)
        }
        val automatic = existing.filter { it.kind != "manual" }
        return BackupCapacityPolicy.plan(automatic.map { SnapshotCapacity(it.id, it.createdAt, it.storedBytes) },
            nextBytes, limits(), protectedIds() + preserveIds)
    }

    fun delete(id: String) {
        checkLocalized(!journal.baseFile.exists()) { AppText.get(R.string.ui_cannot_delete_backups_during_restore) }
        require(validId(id))
        deleteTree(File(backups, id))
    }

    suspend fun beginRestore(id: String, versions: RuntimeVersions) = withContext(Dispatchers.IO) {
        requireLocalized(validId(id)) { AppText.get(R.string.ui_invalid_backup_id) }
        checkLocalized(!journal.baseFile.exists() && !previous.exists()) { AppText.get(R.string.ui_an_unresolved_restore_record_exists_current_data_is_preserved) }
        val backup = File(backups, id)
        val metadata = readMetadata(backup)
        requireLocalized(versions.acceptsBackupKey(metadata.getJSONObject("versions").getString("compatibilityKey"))) {
            AppText.get(R.string.ui_the_backup_does_not_match_the_installed_program_versions)
        }
        val expected = metadata.getJSONArray("entries").let { array ->
            require(array.length() <= 200_000)
            (0 until array.length()).map { Entry.parse(array.getJSONObject(it)) }
        }
        val tree = File(backup, "data")
        requireLocalized(scan(tree) == expected) { AppText.get(R.string.ui_the_backup_is_damaged_or_was_modified_current_data) }
        val size = expected.sumOf { it.bytes }
        requireLocalized(filesDir.usableSpace >= size + 64L * 1024 * 1024) { AppText.get(R.string.ui_insufficient_restore_staging_space) }
        deleteTree(staged)
        try {
            copyTree(tree, staged)
            checkLocalized(scan(staged) == expected) { AppText.get(R.string.ui_restore_staging_verification_failed) }
            // This record precedes every rename. An interrupted uncommitted restore is rolled back.
            writeJournal(id, "prepared")
            move(persistent, previous)
            move(staged, persistent)
            writeJournal(id, "switched")
        } catch (failure: Throwable) {
            if (!journal.baseFile.exists()) deleteTree(staged)
            throw failure
        }
    }

    fun commitRestore() {
        val record = readJournal() ?: error(AppText.get(R.string.ui_restore_record_missing))
        check(record.getString("phase") == "switched" && persistent.isDirectory && previous.isDirectory)
        writeJournal(record.getString("id"), "committed")
        finishCommitted()
    }

    /** Merge selected portable scopes into a private copy; QQ HOME and other scopes stay local. */
    internal suspend fun beginPortableRestore(beforeId: String, versions: RuntimeVersions, source: File,
                                             scopes: List<String> = PortableBackupArchive.SCOPES,
                                             validate: suspend (File) -> Unit) = withContext(Dispatchers.IO) {
        requireLocalized(validId(beforeId)) { AppText.get(R.string.ui_invalid_pre_restore_snapshot_id) }
        checkLocalized(!hasPendingRestore && !previous.exists()) { AppText.get(R.string.ui_an_unresolved_restore_record_exists_current_data_is_preserved) }
        requireLocalized(versions.acceptsBackupKey(readMetadata(File(backups, beforeId)).getJSONObject("versions").getString("compatibilityKey"))) {
            AppText.get(R.string.ui_the_pre_restore_snapshot_does_not_match_the_current)
        }
        validate(source)
        val required = scan(persistent).sumOf { it.bytes } + scan(source).sumOf { it.bytes } + 64L * 1024 * 1024
        requireLocalized(filesDir.usableSpace >= required) { AppText.get(R.string.ui_insufficient_staging_space_for_portable_backup_restore) }
        deleteTree(staged)
        try {
            copyTree(persistent, staged)
            replacePortableScopes(source, scopes)
            validate(staged)
            writeJournal(beforeId, "prepared")
            move(persistent, previous)
            move(staged, persistent)
            writeJournal(beforeId, "switched")
        } catch (failure: Throwable) {
            if (!hasPendingRestore) DurableFiles.delete(staged, writableGuestDirectories = true)
            throw failure
        }
    }

    private suspend fun replacePortableScopes(source: File, scopes: List<String>) {
        val root = staged.toPath()
        val targets = scopes.map { scope ->
            root.resolve(scope).normalize().also { target ->
                requireLocalized(target != root && target.startsWith(root)) {
                    AppText.get(R.string.ui_the_configuration_parent_directory_is_a_link_current_data)
                }
            }
        }
        val parents = linkedSetOf(root)
        for (target in targets) {
            var parent = root
            for (part in root.relativize(target.parent)) {
                parent = parent.resolve(part)
                parents.add(parent)
            }
        }
        // Check every scope before any chmod/delete. A physical immediate parent can
        // still be reached through a symlink such as home -> another persistent tree.
        for (parent in parents) {
            requireLocalized(Files.isDirectory(parent, LinkOption.NOFOLLOW_LINKS) ||
                Files.notExists(parent, LinkOption.NOFOLLOW_LINKS)) {
                AppText.get(R.string.ui_the_configuration_parent_directory_is_a_link_current_data)
            }
        }
        val changedModes = mutableListOf<Pair<Path, Int>>()
        var failure: Throwable? = null
        try {
            for (parent in parents) {
                if (Files.notExists(parent, LinkOption.NOFOLLOW_LINKS)) Files.createDirectory(parent)
                val status = Os.lstat(parent.toString())
                requireLocalized(OsConstants.S_ISDIR(status.st_mode)) {
                    AppText.get(R.string.ui_the_configuration_parent_directory_is_a_link_current_data)
                }
                val mode = status.st_mode and 511
                if (mode and 448 != 448) {
                    changedModes.add(parent to mode)
                    Os.chmod(parent.toString(), mode or 448)
                }
            }
            for ((index, target) in targets.withIndex()) {
                deleteTree(target.toFile())
                copyTree(File(source, scopes[index]), target.toFile())
            }
        } catch (caught: Throwable) {
            failure = caught
            throw caught
        } finally {
            var restoreFailure: Throwable? = null
            for ((parent, mode) in changedModes.asReversed()) {
                try {
                    Os.chmod(parent.toString(), mode)
                } catch (caught: Throwable) {
                    if (failure != null) failure.addSuppressed(caught)
                    else if (restoreFailure != null) restoreFailure.addSuppressed(caught)
                    else restoreFailure = caught
                }
            }
            if (failure == null) restoreFailure?.let { throw it }
        }
    }

    /** Must run before launching any guest. Returns a user-facing result after a real recovery. */
    fun recover(): String? {
        val record = readJournal()
        if (record == null) {
            checkLocalized(!previous.exists()) { AppText.get(R.string.ui_an_unrecognized_old_data_directory_exists_operation_stopped_files) }
            deleteTree(staged)
            val cleaned = finishRetention()
            backups.listFiles().orEmpty().filter { it.name.startsWith(".creating-") }.forEach { deleteTree(it) }
            cleanupRetired(protectedIds())
            return if (cleaned) AppText.get(R.string.ui_previous_automatic_snapshot_cleanup_completed_protected_backups_are_pres) else null
        }
        requireLocalized(validId(record.getString("id")) && record.getString("phase") in setOf("prepared", "switched", "rolling-back", "committed")) {
            AppText.get(R.string.ui_unrecognized_restore_record_all_data_is_preserved)
        }
        if (record.getString("phase") == "committed") {
            finishCommitted()
            return AppText.get(R.string.ui_cleanup_from_the_previous_restore_completed)
        }
        val phase = record.getString("phase")
        val hasPrevious = Files.exists(previous.toPath(), LinkOption.NOFOLLOW_LINKS)
        if (hasPrevious) {
            checkLocalized(previous.isDirectory && !Files.isSymbolicLink(previous.toPath())) { AppText.get(R.string.ui_unexpected_old_data_directory_files_are_preserved) }
        } else {
            checkLocalized(phase in setOf("prepared", "rolling-back") &&
                Files.isDirectory(persistent.toPath(), LinkOption.NOFOLLOW_LINKS)) {
                AppText.get(R.string.ui_old_data_required_for_recovery_is_missing_operation_stopped)
            }
        }
        // Validate the old tree before granting the replay permission. Once durable,
        // rolling-back also covers a second crash after previous was renamed home.
        if (phase != "rolling-back") writeJournal(record.getString("id"), "rolling-back")
        if (hasPrevious) {
            deleteTree(persistent)
            move(previous, persistent)
        }
        deleteTree(staged)
        journal.delete()
        syncDirectory(File(filesDir, "operations"))
        return AppText.get(R.string.ui_the_previous_restore_was_incomplete_original_data_has_been)
    }

    private fun finishCommitted() {
        checkLocalized(persistent.isDirectory && !Files.isSymbolicLink(persistent.toPath())) { AppText.get(R.string.ui_restored_data_directory_is_missing_old_data_is_preserved) }
        deleteTree(previous)
        deleteTree(staged)
        journal.delete()
        syncDirectory(File(filesDir, "operations"))
    }

    /** Journal is durable before publishing the verified new snapshot. Deletions are retryable. */
    private fun finishRetention(): Boolean {
        if (!retention.baseFile.exists() && !File(retention.baseFile.path + ".bak").exists()) return false
        val record = retention.openRead().bufferedReader().use { JSONObject(it.readText()) }
        val newId = record.getString("newId")
        val remove = record.getJSONArray("remove").let { values -> (0 until values.length()).map { values.getString(it) } }
        val preserve = record.getJSONArray("preserve").let { values -> (0 until values.length()).map { values.getString(it) }.toSet() }
        requireLocalized(record.getInt("schema") == 1 && validId(newId) && remove.distinct().size == remove.size &&
            (remove + preserve).all(::validId) && newId !in remove && remove.none { it in preserve }) { AppText.get(R.string.ui_unrecognized_backup_cleanup_record_backups_are_preserved) }
        val current = File(backups, newId)
        if (!current.exists() && File(backups, ".creating-$newId").isDirectory) {
            deleteTree(File(backups, ".creating-$newId"))
        } else {
            checkLocalized(current.isDirectory && !Files.isSymbolicLink(current.toPath()) && File(current, "data").isDirectory &&
                !Files.isSymbolicLink(File(current, "data").toPath())) { AppText.get(R.string.ui_the_new_snapshot_is_missing_old_backups_and_cleanup) }
            checkLocalized(readMetadata(current).getString("kind") in setOf("before-update", "before-restore")) { AppText.get(R.string.ui_invalid_new_automatic_snapshot_record_old_backups_are_preserved) }
            val protected = protectedIds() + preserve + newId
            for (id in remove) {
                if (id in protected) continue
                val source = File(backups, id)
                if (source.exists()) {
                    checkLocalized(source.isDirectory && !Files.isSymbolicLink(source.toPath())) { AppText.get(R.string.ui_unexpected_snapshot_directory_awaiting_cleanup_files_are_preserved) }
                    if (readMetadata(source).getString("kind") !in setOf("before-update", "before-restore")) continue
                    move(source, File(backups, ".deleting-$id"))
                }
                cleanupRetired(protected)
            }
        }
        retention.delete()
        syncDirectory(retention.baseFile.parentFile!!)
        return true
    }

    private fun cleanupRetired(protected: Set<String>) {
        for (file in backups.listFiles().orEmpty().filter { it.name.startsWith(".deleting-") }) {
            val id = file.name.removePrefix(".deleting-")
            requireLocalized(validId(id)) { AppText.get(R.string.ui_unrecognized_backup_cleanup_directory_files_are_preserved) }
            checkLocalized(file.isDirectory && !Files.isSymbolicLink(file.toPath())) { AppText.get(R.string.ui_unexpected_backup_cleanup_directory_files_are_preserved) }
            val keep = File(file, "metadata.json").isFile && readMetadata(file, id).getString("kind") !in setOf("before-update", "before-restore")
            if (id in protected || keep) move(file, File(backups, id))
            else DurableFiles.delete(file, writableGuestDirectories = true)
        }
        if (backups.isDirectory) syncDirectory(backups)
    }

    private fun readJournal(): JSONObject? {
        if (!journal.baseFile.exists() && !File(journal.baseFile.path + ".bak").exists()) return null
        return journal.openRead().bufferedReader().use { JSONObject(it.readText()) }
    }

    private fun writeJournal(id: String, phase: String) = writeAtomic(journal.baseFile,
        JSONObject().put("schema", 1).put("id", id).put("phase", phase))

    private fun readMetadata(directory: File, expectedId: String = directory.name): JSONObject {
        val file = File(directory, "metadata.json")
        requireLocalized(file.isFile && !Files.isSymbolicLink(directory.toPath()) && file.length() <= 128L * 1024 * 1024) { AppText.get(R.string.ui_backup_information_is_missing_or_too_large) }
        val metadata = JSONObject(file.readText())
        requireLocalized(metadata.getInt("schema") == 1 && metadata.getString("id") == expectedId) { AppText.get(R.string.ui_unsupported_backup_format) }
        return metadata
    }

    private fun info(metadata: JSONObject, metadataBytes: Long): BackupInfo {
        val versions = metadata.getJSONObject("versions")
        val bytes = metadata.getLong("bytes")
        requireLocalized(bytes >= 0 && metadataBytes >= 0) { AppText.get(R.string.ui_invalid_backup_size_record) }
        return BackupInfo(metadata.getString("id"), metadata.getLong("createdAt"), metadata.getString("kind"),
            bytes, metadata.getJSONArray("entries").length(),
            versions.keys().asSequence().filter { it != "compatibilityKey" }.associateWith { versions.getString(it) },
            Math.addExact(bytes, metadataBytes))
    }

    private suspend fun scan(directory: File): List<Entry> {
        requireLocalized(directory.isDirectory && !Files.isSymbolicLink(directory.toPath())) { AppText.get(R.string.ui_data_directory_is_missing_or_invalid) }
        val entries = ArrayList<Entry>()
        NativeFiles.scanBatches(directory, NativeFiles.LOCAL) { json ->
            val values = JSONArray(json)
            for (index in 0 until values.length()) entries += Entry.parse(values.getJSONObject(index))
        }
        return entries
    }

    private suspend fun copyTree(source: File, destination: File) {
        check(!destination.exists())
        NativeFiles.copyTree(source, destination)
    }

    private fun move(source: File, destination: File) {
        checkLocalized(!Files.exists(destination.toPath(), LinkOption.NOFOLLOW_LINKS) && source.renameTo(destination)) { AppText.get(R.string.ui_cannot_switch_data_directories_recovery_records_are_preserved) }
        syncDirectory(destination.parentFile!!)
    }

    private fun writeAtomic(file: File, value: JSONObject) {
        file.parentFile!!.mkdirs()
        val atomic = AtomicFile(file)
        val stream = atomic.startWrite()
        try { stream.write(value.toString().toByteArray(Charsets.UTF_8)); atomic.finishWrite(stream) }
        catch (failure: Throwable) { atomic.failWrite(stream); throw failure }
        syncDirectory(file.parentFile!!)
    }

    private fun syncDirectory(directory: File) {
        check(directory.isDirectory)
        val descriptor = Os.open(directory.path, OsConstants.O_RDONLY, 0)
        try { Os.fsync(descriptor) } finally { Os.close(descriptor) }
    }

    private fun deleteTree(directory: File) = DurableFiles.delete(directory, writableGuestDirectories = true)

    private fun validId(id: String) = runCatching { UUID.fromString(id).toString() == id }.getOrDefault(false)
}
