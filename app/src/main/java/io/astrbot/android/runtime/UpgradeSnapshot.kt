package io.astrbot.android.runtime

import android.util.AtomicFile
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest

/** First 2.0 start. Save only the managed files that preparation can change, outside user exports. */
internal object UpgradeSnapshot {
    private const val RESERVE = 64L * 1024 * 1024
    private val paths = listOf(
        "astrbot/data/cmd_config.json", "manager/bigfish-setup.json",
        "astrbot/data/config/astrbot_plugin_memory_companion_config.json",
        "astrbot/data/config/astrbot_plugin_group_chat_plus_config.json",
        "astrbot/data/plugins/astrbot_plugin_android_observer/main.py",
        "astrbot/data/plugins/astrbot_plugin_android_observer/.android-manager-owned.json",
    )

    @Synchronized fun save(files: File, available: Long = files.usableSpace) {
        val root = File(files, "persistent")
        val target = File(files, "manager/before-2.0")
        val stage = File(files, "manager/before-2.0.staging")
        for (path in listOf(root, target.parentFile!!, target, stage)) require(!Files.isSymbolicLink(path.toPath()))
        if (target.isDirectory) {
            require(DurableFiles.read(File(target, "manifest.json"))?.optInt("schema") == 1) { "升级前备份标识异常，已保留原有数据" }
            return
        }
        val sources = paths.mapNotNull { relative ->
            val file = File(root, relative)
            if (!DurableFiles.exists(file)) return@mapNotNull null
            for (candidate in listOf(file, File(file.path + ".bak"))) {
                require(candidate.canonicalFile.toPath().startsWith(root.canonicalFile.toPath()))
                require(!Files.isSymbolicLink(candidate.toPath()))
                if (candidate.exists()) require(candidate.isFile && candidate.length() <= 16L * 1024 * 1024)
            }
            relative to file
        }
        val bytes = sources.sumOf { (_, file) -> maxOf(file.length(), File(file.path + ".bak").length()) }
        check(available >= bytes + RESERVE) { "升级前备份空间不足，请先腾出空间" }
        DurableFiles.delete(stage)
        check(stage.mkdirs())
        val entries = JSONObject()
        for ((relative, file) in sources) {
            val old = AtomicFile(file).openRead().use { it.readBytes() }
            val copy = File(stage, file.name)
            copy.outputStream().use { it.write(old); it.fd.sync() }
            check(old.contentEquals(copy.readBytes())) { "升级前备份校验失败" }
            entries.put(relative, MessageDigest.getInstance("SHA-256").digest(old).joinToString("") { "%02x".format(it) })
        }
        DurableFiles.write(File(stage, "manifest.json"), JSONObject().put("schema", 1).put("files", entries))
        DurableFiles.move(stage, target)
    }
}
