// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android.runtime

import android.content.Context
import android.os.StatFs
import android.system.Os
import io.astrbot.android.core.NativeArchive
import io.astrbot.android.core.ServiceId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.SecureRandom

/** Private platform distribution. Vendor JavaScript, authentication and agreements are preserved. */
class BigFishSnowLuma(private val context: Context) {
    private val runtime = BootstrapRuntime(context)
    private val root = File(context.filesDir, "manager/extensions/snowluma")
    private val state = File(context.filesDir, "persistent/snowluma")
    private val asset = "snowluma/arm64-v8a"
    private val commandPreferences get() = context.getSharedPreferences("bigfish_qq_commands", Context.MODE_PRIVATE)
    fun statusCommandEnabled(): Boolean = commandPreferences.getBoolean("status_enabled", true)
    fun setStatusCommandEnabled(enabled: Boolean) {
        check(commandPreferences.edit().putBoolean("status_enabled", enabled).commit()) { "状态指令设置未能保存" }
    }
    fun fullDesktopEnabled(): Boolean = commandPreferences.getBoolean("full_desktop", false)
    fun setFullDesktopEnabled(enabled: Boolean) {
        check(commandPreferences.edit().putBoolean("full_desktop", enabled).commit()) { "画面设置未能保存" }
    }
    fun versionLockEnabled(): Boolean = QqHotUpdateGuard.lockEnabled(context)
    fun setVersionLockEnabled(enabled: Boolean) = QqHotUpdateGuard.setLockEnabled(context, enabled)
    private fun log(message: String) {
        RuntimeStore.log(context, LogCategory.MANAGER).append("${java.time.Instant.now()} $message")
    }

    internal suspend fun prepare(progress: (String, Float?) -> Unit): QqPlatform.Bridge = withContext(Dispatchers.IO) {
        fun report(message: String, fraction: Float? = null) {
            log(message)
            progress(message, fraction)
        }
        try {
            withTimeout(PREPARE_TIMEOUT_MS) { prepareInner(::report) }
        } catch (failure: TimeoutCancellationException) {
            throw IllegalStateException("准备 SnowLuma 运行层超时（超过 15 分钟）。请检查可用存储后重试；未完成的解压文件已保留，下次会继续。")
        }
    }

    private suspend fun prepareInner(report: (String, Float?) -> Unit): QqPlatform.Bridge {
        val coroutine = currentCoroutineContext()
        check(runtime.abi == "arm64-v8a") { "此 SnowLuma 私用版本需要 ARM64 手机" }
        val desktop = DesktopRepository(context)
        if (!desktop.configuration().installed) desktop.install { report(it, 0.02f) }
        desktop.prepareAccess()
        if (!desktop.configuration().qqInstalled) {
            report("正在离线更新 SnowLuma 使用的 QQ", 0.04f)
            desktop.installQq { report(it, 0.04f) }
        }
        val loginPage = context.assets.open("runtime/bigfish-login.html").use { it.readBytes() }
        val pageTarget = File(runtime.rootfs, "usr/share/novnc/bigfish-login.html")
        if (!pageTarget.isFile || !pageTarget.readBytes().contentEquals(loginPage)) {
            pageTarget.writeBytes(loginPage); Os.chmod(pageTarget.path, 384)
        }
        report("正在准备 SnowLuma ARM64 运行层", 0.06f)
        root.mkdirs(); Os.chmod(root.path, 448)
        val manifest = context.assets.open("$asset/manifest.json").bufferedReader().use { JSONObject(it.readText()) }
        val unpacked = manifest.getLong("unpackedBytes")
        val target = File(root, "runtime")
        val installed = DurableFiles.read(File(target, ".bigfish-runtime.json"))
        if (installed?.optString("sha256") != manifest.getString("sha256") ||
            listOf("node", "index.mjs", "native/snowluma-linux-arm64.so", "native/snowluma-linux-arm64.node").any { !File(target, it).isFile }) {
            val needed = unpacked * 2 + 64L * 1024 * 1024
            val available = StatFs(context.filesDir.path).availableBytes
            check(available >= needed) {
                "准备 SnowLuma 运行层需要约 ${needed / 1024 / 1024} MB 可用空间，当前仅 ${available / 1024 / 1024} MB"
            }
            val staging = File(root, "runtime.installing")
            if (!staging.isDirectory || java.nio.file.Files.isSymbolicLink(staging.toPath())) {
                DurableFiles.delete(staging) { coroutine.ensureActive() }
                check(staging.mkdirs())
            }
            // The old marker can survive cancellation between verification and the directory swap.
            val marker = File(staging, ".bigfish-runtime.json")
            if (DurableFiles.exists(marker) || File(marker.path + ".new").exists()) DurableFiles.removeRecord(marker)
            val entries = manifest.getJSONObject("files")
            var lastProgress = 0L
            try {
                report("正在校验并解压 QQ 服务", 0.12f)
                context.assets.openFd("$asset/runtime.tar.bin").use { fd ->
                    NativeArchive.extractManifestTar(
                        fd.parcelFileDescriptor.fd,
                        fd.startOffset,
                        fd.declaredLength,
                        manifest.getString("sha256"),
                        entries.toString(),
                        staging.path,
                        unpacked,
                    ) { name, written, totalBytes ->
                        if (written != totalBytes && written - lastProgress < 2L * 1024 * 1024) return@extractManifestTar
                        lastProgress = written
                        val fraction = 0.15f + 0.75f * (written.toFloat() / totalBytes.toFloat().coerceAtLeast(1f))
                        report("正在解压 $name（已写 ${written / 1024 / 1024} / ${totalBytes / 1024 / 1024} MB）", fraction)
                    }
                }
                DurableFiles.write(File(staging, ".bigfish-runtime.json"), manifest)
                report("正在切换运行层目录", 0.92f)
                val previous = File(root, "runtime.previous")
                DurableFiles.delete(previous) { coroutine.ensureActive() }
                if (target.exists()) DurableFiles.move(target, previous)
                DurableFiles.move(staging, target)
                DurableFiles.delete(previous) { coroutine.ensureActive() }
            } catch (failure: java.io.IOException) {
                if (staging.exists()) DurableFiles.delete(staging) { coroutine.ensureActive() }
                throw IllegalStateException("QQ 服务文件未通过校验或写入失败，请检查可用空间后重试", failure)
            }
        }
        report("正在清理旧文件并同步消息通道", 0.95f)
        LegacyRuntimeCleanup(context).prepare()
        io.astrbot.android.core.SnowStateMigration.migrate(File(context.filesDir, "persistent"), DurableFiles::move)
        LegacySnowPaths.migrate(File(context.filesDir, "persistent"))
        Os.chmod(state.path, 448)
        val secret = File(state, "bootstrap-password")
        if (!secret.exists()) {
            val password = "Az7!" + ByteArray(32).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
            val atomic = android.util.AtomicFile(secret); val stream = atomic.startWrite()
            try { Os.fchmod(stream.fd, 384); stream.write(password.toByteArray()); atomic.finishWrite(stream) }
            catch (failure: Throwable) { atomic.failWrite(stream); throw failure }
        }
        val endpoint = requireNotNull(RuntimeConfiguration(context).read(ServiceId.SNOWLUMA).endpoint)
        val manager = File(state, "manager.json")
        val config = JSONObject().put("port", endpoint.port)
            .put("desktopGeometry", if (fullDesktopEnabled()) "1280x800" else "720x960")
        if (DurableFiles.read(manager)?.toString() != config.toString()) DurableFiles.write(manager, config)
        Os.chmod(manager.path, 384)
        val bridge = syncOneBot()
        val script = context.assets.open("runtime/bigfish_snowluma.py").use { it.readBytes() }
        val launcher = File(root, "launch.py")
        if (!launcher.isFile || !launcher.readBytes().contentEquals(script)) { launcher.writeBytes(script); Os.chmod(launcher.path, 448) }
        val guard = QqHotUpdateGuard.applyIfLocked(context)
        guard?.message?.let { report(it, 0.98f) }
        report("SnowLuma 运行层已准备完成", 1f)
        return bridge
    }

    private fun syncOneBot(): QqPlatform.Bridge {
        val bot = JSONObject(File(context.filesDir, "persistent/astrbot/data/cmd_config.json").readText())
        val bridge = QqPlatform.bridge(bot)
            ?: error("请先完成机器人设置，创建本机 QQ 消息通道")
        check(bridge.port in 1024..65535)
        val client = JSONObject().put("name", "WhaleTalk-AstrBot").put("enabled", bridge.enabled)
            .put("url", "ws://127.0.0.1:${bridge.port}/ws").put("role", "Universal")
            .put("accessToken", bridge.token).put("messageFormat", "array")
            .put("reportSelfMessage", false).put("reconnectIntervalMs", 5000)
        val configDir = File(state, "config").apply { mkdirs() }
        val files = (listOf(File(configDir, "onebot.json")) + configDir.listFiles().orEmpty()
            .filter { it.name.matches(Regex("onebot_[0-9]{5,20}\\.json")) }).distinctBy { it.path }
        val inheritedStatus = DurableFiles.read(File(configDir, "onebot.json"))?.optJSONObject("statusCommand")
        for (file in files) {
            val document = DurableFiles.read(file) ?: JSONObject()
            val before = document.toString()
            val networks = document.optJSONObject("networks") ?: JSONObject()
                .put("httpServers", JSONArray()).put("httpClients", JSONArray()).put("wsServers", JSONArray())
            val clients = networks.optJSONArray("wsClients") ?: JSONArray()
            val retained = JSONArray()
            for (i in 0 until clients.length()) { val value = clients.getJSONObject(i); if (value.optString("name") !in setOf("BigFish-AstrBot", "WhaleTalk-AstrBot")) retained.put(value) }
            retained.put(JSONObject(client.toString()))
            networks.put("wsClients", retained); document.put("networks", networks)
            document.put("statusCommand", SnowStatusCommand.configuration(document.optJSONObject("statusCommand"), statusCommandEnabled(),
                if (document.optString("mode") == "snapshot") null else inheritedStatus))
            if (before != document.toString()) DurableFiles.write(file, document)
            Os.chmod(file.path, 384)
        }
        return bridge
    }

    fun password(): String = File(state, "bootstrap-password").readText().trim()

    fun requestBridgeRestart(): Boolean = runCatching {
        state.mkdirs()
        val request = File(state, "restart-bridge.req")
        val tmp = File.createTempFile(".restart-bridge-", ".tmp", state)
        try {
            val id = java.util.UUID.randomUUID().toString()
            java.io.FileOutputStream(tmp).use { out ->
                out.write(id.toByteArray(Charsets.UTF_8))
                out.fd.sync()
            }
            Os.chmod(tmp.path, 384)
            Os.rename(tmp.path, request.path)
        } finally {
            tmp.delete()
        }
        true
    }.getOrDefault(false)

    /** True while SnowLuma Node is soft-restarting or within the brief hook re-attach grace period. */
    fun isBridgeRestarting(nowMillis: Long = System.currentTimeMillis()): Boolean = runCatching {
        if (File(state, "restart-bridge.req").isFile) return true
        val status = DurableFiles.read(File(state, "bridge-status.json")) ?: return false
        val phase = status.optString("state")
        val updatedAt = status.optLong("updatedAtMs", 0L)
        val age = (nowMillis - updatedAt).coerceAtLeast(0L)
        when (phase) {
            "restarting" -> age <= 30_000L
            "ready" -> status.optInt("generation", 1) > 1 && age <= 15_000L
            else -> false
        }
    }.getOrDefault(false)

    companion object {
        const val PREPARE_TIMEOUT_MS = 15 * 60 * 1000L
    }
}
