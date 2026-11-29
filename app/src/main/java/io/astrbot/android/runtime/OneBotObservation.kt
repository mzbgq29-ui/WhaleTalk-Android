package io.astrbot.android.runtime

import io.astrbot.android.AppText
import io.astrbot.android.R

import android.content.Context
import android.os.SystemClock
import android.util.AtomicFile
import io.astrbot.android.core.OneBotState
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.security.MessageDigest
import java.util.UUID

/** A private, expiring observation of actual aiocqhttp socket objects, bound to one launch. */
internal class OneBotObservation(private val context: Context) {
    @Volatile var nonce: String? = null
        private set
    private val snapshot = File(context.filesDir, "persistent/manager/onebot-observation.json")

    fun prepareLaunch(): String {
        nonce = null
        installManagedPlugin("observer", "astrbot_plugin_android_observer", listOf("main.py", "metadata.yaml"))
        installManagedPlugin("workbench", "astrbot_plugin_whaletalk_workbench",
            listOf("main.py", "tasks.py", "bili.py", "metadata.yaml", "letters.py", "douyin.py"))
        return UUID.randomUUID().toString().also { nonce = it }
    }

    fun query(account: String?): OneBotState = runCatching {
        val launch = nonce ?: return OneBotState.UNKNOWN
        require(snapshot.isFile && snapshot.length() <= 64 * 1024)
        val value = JSONObject(snapshot.readText())
        require(value.getInt("schema") == 1 && value.getString("nonce") == launch)
        // Include suspend time so reopening after sleep cannot reuse an old connection report.
        val age = SystemClock.elapsedRealtime() - value.getLong("elapsedMs")
        require(age in 0..12_000)
        val file = File(context.filesDir, "persistent/astrbot/data/cmd_config.json")
        require(file.length() <= 8 * 1024 * 1024)
        val platforms = JSONObject(file.readText()).optJSONArray("platform") ?: return OneBotState.UNKNOWN
        val fingerprints = (0 until platforms.length()).map { platforms.getJSONObject(it) }
            .filter { it.optString("type") == "aiocqhttp" && it.optBoolean("enable") }
            .map { config -> hash(launch, listOf(config.getString("id"), config.getString("ws_reverse_host"),
                config.getInt("ws_reverse_port").toString(), config.optString("ws_reverse_token").takeUnless { it == "null" }.orEmpty()).joinToString("\u0000")) }
        val entries = value.getJSONArray("adapters")
        val observed = (0 until entries.length()).map { entries.getJSONObject(it) }
        // A configuration edit or adapter restart must first produce a matching live observation.
        require(fingerprints.size == observed.size && fingerprints.toSet().size == fingerprints.size)
        require(observed.map { it.getString("fingerprint") }.toSet() == fingerprints.toSet())
        if (fingerprints.isEmpty()) return OneBotState.UNCONFIGURED
        require(observed.all { it.getBoolean("supported") })
        val accounts = observed.flatMap { entry -> entry.getJSONArray("universal").let { a -> (0 until a.length()).map { a.getString(it) } } }
        if (!account.isNullOrBlank() && hash(launch, account) in accounts) return OneBotState.CONNECTED
        if (accounts.isNotEmpty() || observed.any { it.getBoolean("partial") }) return OneBotState.UNKNOWN
        OneBotState.DISCONNECTED
    }.getOrDefault(OneBotState.UNKNOWN)

    private fun installManagedPlugin(assetFolder: String, plugin: String, files: List<String>) {
        runCatching {
            val directory = File(context.filesDir, "persistent/astrbot/data/plugins/$plugin")
            require(!Files.isSymbolicLink(directory.toPath()))
            // Android aliases /data/user/0 to /data/data on this device.
            require(directory.canonicalFile.toPath().startsWith(File(context.filesDir, "persistent").canonicalFile.toPath()))
            val marker = File(directory, ".android-manager-owned.json")
            val assets = files.associateWith { context.assets.open("$assetFolder/$it").use { input -> input.readBytes() } }
            val hashes = JSONObject().apply { assets.forEach { (name, content) -> put(name, sha256(content)) } }
            val installed = if (directory.exists()) {
                require(atomicHash(marker, 4096) != null)
                requireNotNull(DurableFiles.read(marker))
            } else {
                require(directory.mkdirs())
                DurableFiles.sync(directory.parentFile!!)
                JSONObject()
            }
            val pending = installed.optJSONObject("pending")
            val previous = if (pending == null) installed else installed.getJSONObject("previous")
            val current = JSONObject()
            for (name in assets.keys) {
                val file = File(directory, name)
                val before = previous.optString(name)
                val after = pending?.optString(name).orEmpty()
                val actual = atomicHash(file)
                if (actual == null) {
                    // A new asset can be absent until its first successful upgrade.
                    require(before.isEmpty())
                } else {
                    require(actual == before || actual == after)
                    current.put(name, actual)
                }
            }
            for (name in previous.keys()) require(name in assets)
            if (current.toString() != hashes.toString() || pending != null) {
                DurableFiles.write(marker, JSONObject().put("previous", current).put("pending", hashes))
                for ((name, content) in assets) {
                    if (current.optString(name) == hashes.getString(name)) continue
                    val atomic = AtomicFile(File(directory, name))
                    val stream = atomic.startWrite()
                    try { stream.write(content); atomic.finishWrite(stream) }
                    catch (failure: Throwable) { atomic.failWrite(stream); throw failure }
                    require(atomicHash(File(directory, name)) == hashes.getString(name))
                }
                DurableFiles.sync(directory)
                DurableFiles.write(marker, hashes)
            }
        }.onFailure {
            RuntimeStore.log(context, LogCategory.MANAGER).append(if (assetFolder == "observer") AppText.get(R.string.ui_the_connection_observer_plugin_is_missing_or_modified_connection) else "鱼鱼工作台插件安装失败，请检查插件目录。")
        }
    }

    private fun atomicHash(file: File, sizeLimit: Long = 64 * 1024): String? {
        val existing = listOf(file, File(file.path + ".bak")).filter { Files.exists(it.toPath(), NOFOLLOW_LINKS) }
        if (existing.isEmpty()) return null
        require(existing.all { !Files.isSymbolicLink(it.toPath()) && it.isFile && it.length() <= sizeLimit })
        return AtomicFile(file).openRead().use { sha256(it.readBytes()) }
    }

    companion object {
        internal fun hash(nonce: String, value: String) = sha256("$nonce:$value".toByteArray(Charsets.UTF_8))
        private fun sha256(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}
