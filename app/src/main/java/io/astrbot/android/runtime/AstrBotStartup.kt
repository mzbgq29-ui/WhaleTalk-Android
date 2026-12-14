package io.astrbot.android.runtime

import android.content.Context
import android.util.AtomicFile
import io.astrbot.android.AppText
import io.astrbot.android.R
import org.json.JSONObject
import java.io.File

/** Startup evidence stays outside the user-data tree and is bound to the actual launch. */
internal class AstrBotStartup(private val context: Context) {
    @Volatile private var nonce: String? = null
    private var consumedRestart: String? = null
    private val directory = File(context.filesDir, "manager")
    fun prepare(launch: String, preset: PersonaPreset?) {
        nonce = null
        consumedRestart = null
        directory.mkdirs()
        for (name in listOf("log_limits.py", "managed_restart.py", "whaletalk_runtime_patches.py", "whaletalk_chat.py",
            "astrbot_instance.py", "initial_persona.py", "mobile_imports.py", "launch_astrbot.py")) {
            val content = context.assets.open("runtime/$name").use { it.readBytes() }
            val target = File(directory, name)
            if (!java.nio.file.Files.isSymbolicLink(target.toPath()) && !File(target.path + ".bak").exists() &&
                target.isFile && target.length() == content.size.toLong() &&
                runCatching { target.readBytes().contentEquals(content) }.getOrDefault(false)) {
                continue
            }
            val script = AtomicFile(target)
            val output = script.startWrite()
            try {
                output.write(content)
                script.finishWrite(output)
            } catch (failure: Throwable) { script.failWrite(output); throw failure }
        }
        if (preset != null) DurableFiles.write(File(directory, "initial-persona.json"),
            JSONObject().put("nonce", launch).put("id", preset.databaseId).put("prompt", preset.prompt))
        nonce = launch
    }
    /** Only the lock-holding launcher can report readiness. A blocked peer never overwrites it. */
    fun blockedMessage(): String {
        val status = runCatching {
            val file = File(directory, "astrbot-blocked.json")
            require(file.isFile && file.length() <= 1024)
            val result = JSONObject(file.readText())
            require(result.getString("nonce") == nonce)
            result.getString("status")
        }.getOrNull()
        return AppText.get(when (status) {
            "healthy" -> R.string.astrbot_instance_healthy
            "starting" -> R.string.astrbot_instance_starting
            "unknown-port" -> R.string.astrbot_instance_unknown_port
            "cleanup-failed" -> R.string.astrbot_instance_cleanup_failed
            "configuration" -> R.string.ui_webui_address_or_configuration_is_unrecognized_the_original_file
            else -> R.string.astrbot_instance_busy
        })
    }
    private fun record(): JSONObject? = runCatching {
        val expected = nonce ?: return null
        val file = File(directory, "astrbot-startup.json")
        require(file.isFile && file.length() <= 4096)
        val record = JSONObject(file.readText())
        require(record.getInt("schema") == 1 && record.getString("nonce") == expected)
        record
    }.getOrNull()
    fun migration(): String = record()?.optString("migration")
        ?.takeIf { it in setOf("pending", "passed", "failed", "unsupported") } ?: "unknown"
    fun launchId(): String? = record()?.optString("launchId")?.takeIf { it.matches(Regex("[0-9a-f]{32}")) }
    fun consumeRestartRequest(exitCode: Int): Boolean {
        if (exitCode != 75) return false
        val value = record() ?: return false
        val launch = value.optString("launchId").takeIf { it.matches(Regex("[0-9a-f]{32}")) } ?: return false
        if (value.optString("migration") != "restart-requested" || value.optString("restartPolicy") != "managed" || consumedRestart == launch) return false
        consumedRestart = launch
        return true
    }
}
