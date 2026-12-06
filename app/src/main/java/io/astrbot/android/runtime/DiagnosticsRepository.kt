package io.astrbot.android.runtime

import io.astrbot.android.checkLocalized
import io.astrbot.android.requireLocalized
import io.astrbot.android.requireNotNullLocalized

import io.astrbot.android.AppText
import io.astrbot.android.R

import android.app.ActivityManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import androidx.webkit.WebViewCompat
import io.astrbot.android.BuildConfig
import io.astrbot.android.core.SecretRedactor
import io.astrbot.android.core.ServiceId
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.io.*
import java.util.UUID
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** Read-only collection. Does not initialize guests, recover journals, or copy business files. */
class DiagnosticsRepository(private val context: Context) {
    private val cache = File(context.cacheDir, "diagnostics-export")

    suspend fun export(destination: Uri, snapshot: ManagerState, progress: (String) -> Unit) = withContext(Dispatchers.IO) {
        // Controller serialization guarantees an older folder cannot belong to another export.
        DurableFiles.delete(cache)
        checkLocalized(cache.mkdirs()) { AppText.get(R.string.ui_cannot_prepare_diagnostic_cache) }
        try {
            requireLocalized(cache.usableSpace >= MAX_ARCHIVE + RESERVE) { AppText.get(R.string.ui_insufficient_diagnostic_cache_space) }
            progress(AppText.get(R.string.ui_collecting_system_version_and_runtime_information))
            val report = report(snapshot)
            val entries = mutableListOf<Pair<String, File>>()
            val logs = JSONArray()
            for (category in LogCategory.entries) {
                currentCoroutineContext().ensureActive()
                progress(AppText.get(R.string.ui_collecting_redacted_logs, category.label))
                val name = "logs/${category.name.lowercase()}.log"
                val file = File(cache, name).apply { parentFile!!.mkdirs() }
                var status = "collected"
                try {
                    file.bufferedWriter(Charsets.UTF_8).use { target ->
                        val coroutine = currentCoroutineContext()
                        val checked = object : FilterWriter(target) {
                            override fun write(value: String, offset: Int, count: Int) {
                                coroutine.ensureActive(); super.write(value, offset, count)
                            }
                        }
                        RuntimeStore.log(context, category).exportTo(checked, maxFileBytes = LOG_FILE_LIMIT)
                    }
                } catch (failure: CancellationException) { throw failure }
                catch (_: Exception) {
                    // Discard partial output and exception text, which can contain source data.
                    status = "unavailable"
                    file.writeText(AppText.get(R.string.ui_some_logs_are_unreadable_partial_content_and_original_errors))
                }
                requireLocalized(file.length() <= MAX_LOG_OUTPUT) { AppText.get(R.string.ui_diagnostic_logs_exceed_the_collection_limit) }
                entries += name to file
                logs.put(JSONObject().put("category", category.name).put("entry", name).put("status", status).put("bytes", file.length()))
            }
            report.put("logs", logs)
            report.put("prepareStatus", prepareStatus())
            val errorFile = File(context.filesDir, "manager/last-preparation-error.json")
            val errorText = DurableFiles.read(errorFile)?.let { SecretRedactor.redact(it.toString(2)).take(8000) }
            if (errorText != null) report.put("lastPreparationError", errorText)
            val archive = File(cache, "diagnostics.zip")
            ZipOutputStream(BufferedOutputStream(FileOutputStream(archive))).use { zip ->
                fun text(name: String, value: String) { zip.putNextEntry(ZipEntry(name)); zip.write(value.toByteArray(Charsets.UTF_8)); zip.closeEntry() }
                text("report.json", report.toString(2))
                text("README.txt", NOTICE)
                if (errorText != null) text("last-preparation-error.json", errorText)
                val buffer = ByteArray(128 * 1024)
                entries.forEach { (name, file) ->
                    zip.putNextEntry(ZipEntry(name))
                    file.inputStream().use { input -> while (true) {
                        currentCoroutineContext().ensureActive()
                        val count = input.read(buffer); if (count < 0) break
                        zip.write(buffer, 0, count)
                    } }
                    zip.closeEntry()
                }
            }
            requireLocalized(archive.length() in 1..MAX_ARCHIVE) { AppText.get(R.string.ui_diagnostic_archive_exceeds_the_size_limit) }
            progress(AppText.get(R.string.ui_writing_diagnostics_to_the_selected_file))
            requireNotNullLocalized(context.contentResolver.openOutputStream(destination, "wt")) { AppText.get(R.string.ui_cannot_write_the_selected_diagnostic_file) }.use { output ->
                archive.inputStream().use { input ->
                    val buffer = ByteArray(128 * 1024)
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val count = input.read(buffer); if (count < 0) break
                        output.write(buffer, 0, count)
                    }
                }
                output.flush()
            }
        } finally { DurableFiles.delete(cache) }
    }

    private fun report(snapshot: ManagerState): JSONObject {
        fun safe(text: String, limit: Int = 2048) = SecretRedactor.redact(text).take(limit)
        val runtimeRoot = File(context.filesDir, "runtime-data/ubuntu")
        val inspection = if (File(runtimeRoot, ".astrbot-bootstrap.json").isFile)
            InstalledVersionInspection.read(runtimeRoot) else null
        val versions = inspection?.components
        val storageSpace = StorageSpace.read(context)
        val system = JSONObject().put("manufacturer", safe(Build.MANUFACTURER, 128)).put("model", safe(Build.MODEL, 128))
            .put("androidVersion", safe(Build.VERSION.RELEASE, 64)).put("api", Build.VERSION.SDK_INT)
            .put("kernel", safe(BootstrapRuntime.currentKernelVersion(), 128))
            .put("supportedAbis", JSONArray(Build.SUPPORTED_ABIS.toList()))
            .put("availableStorageBytes", storageSpace.availableBytes ?: JSONObject.NULL)
            .put("storagePressure", storageSpace.pressure.name)
        StorageUsageRepository(context).appStorage()?.let { usage ->
            system.put("appStorageBytes", JSONObject().put("app", usage.app).put("data", usage.data).put("cacheIncludedInData", usage.cache))
        }
        runCatching { WebViewCompat.getCurrentWebViewPackage(context)?.versionName }.getOrNull()?.let { system.put("webViewVersion", safe(it, 128)) }
        runCatching { context.getSystemService(PowerManager::class.java) }.getOrNull()?.let { power ->
            system.put("interactive", power.isInteractive).put("powerSaveMode", power.isPowerSaveMode)
                .put("ignoringBatteryOptimizations", power.isIgnoringBatteryOptimizations(context.packageName))
        }
        runCatching {
            ActivityManager.MemoryInfo().also { context.getSystemService(ActivityManager::class.java).getMemoryInfo(it) }
        }.getOrNull()?.let { system.put("totalMemoryBytes", it.totalMem).put("availableMemoryBytes", it.availMem).put("lowMemory", it.lowMemory) }
        val machineIdPresent = runCatching {
            val file = File(context.filesDir, "persistent/manager/machine-id")
            file.isFile && io.astrbot.android.core.RuntimeDnsPolicy.isValidMachineId(file.readText())
        }.getOrDefault(false)
        val resolvNameservers = runCatching {
            val file = File(runtimeRoot, "etc/resolv.conf")
            if (!file.isFile) emptyList()
            else file.readLines().mapNotNull { line ->
                val trimmed = line.trim()
                if (trimmed.startsWith("nameserver ")) trimmed.removePrefix("nameserver ").trim().takeIf { it.isNotEmpty() } else null
            }.take(6)
        }.getOrDefault(emptyList())
        val manager = JSONObject().put("environmentInstalled", snapshot.environmentInstalled).put("componentsReady", snapshot.componentsReady)
            .put("maintenance", snapshot.maintenance.name).put("phase", safe(snapshot.phase))
            .put("versionNotice", inspection?.notice ?: JSONObject.NULL)
            .put("prootNoSeccomp", BootstrapRuntime.isSeccompDisabledForCurrentKernel(context))
            .put("machineIdPresent", machineIdPresent)
            .put("resolvConfNameservers", JSONArray(resolvNameservers))
            .put("sharedBackupInterval", SharedBackupSettings(context).interval().name)
            .put("autoReconnectEnabled", AutoReconnectSettings(context).enabled())
            .put("lastError", snapshot.error?.let { safe(it) } ?: JSONObject.NULL)
        val network = NetworkConnectivity.snapshot(context).let {
            JSONObject().put("state", it.state.name).put("checkedAt", it.checkedAtMillis ?: JSONObject.NULL)
        }
        val interrupted = JSONObject()
        mapOf("dataRestore" to "restore.json", "programUpdate" to "update.json", "runtimeUpdate" to "runtime-update.json", "personaChange" to "persona.json").forEach { (key, name) ->
            interrupted.put(key, DurableFiles.exists(File(context.filesDir, "operations/$name")))
        }
        val services = JSONObject()
        ServiceId.entries.forEach { id ->
            val state = snapshot.services.getValue(id)
            val connection = snapshot.webUis.getValue(id)
            services.put(id.name, JSONObject().put("desiredRunning", state.desiredRunning).put("process", state.process.name)
                .put("health", state.health.name).put("qq", state.qq.name).put("oneBot", state.oneBot.name)
                .put("checkedAt", state.checkedAtMillis ?: JSONObject.NULL)
                .put("lastAnomaly", state.history.lastAnomaly?.let { JSONObject().put("atMillis", it.atMillis).put("summary", safe(it.summary)) } ?: JSONObject.NULL)
                .put("lastRecovery", state.history.lastRecovery?.let { JSONObject().put("atMillis", it.atMillis).put("summary", safe(it.summary)) } ?: JSONObject.NULL)
                .put("processGeneration", state.processGeneration).put("detail", safe(state.detail))
                .put("webUiEnabled", connection.enabled).put("webUiRecognized", connection.endpoint != null)
                .put("webUiPort", connection.endpoint?.port ?: JSONObject.NULL)
                .put("webUiScheme", connection.endpoint?.scheme ?: JSONObject.NULL))
        }
        return JSONObject().put("schema", 1).put("format", "astrbot-android-diagnostics")
            .put("id", UUID.randomUUID().toString()).put("createdAt", System.currentTimeMillis())
            .put("app", JSONObject().put("package", context.packageName).put("version", BuildConfig.VERSION_NAME)
                .put("versionCode", BuildConfig.VERSION_CODE).put("debug", BuildConfig.DEBUG).put("bundledRuntime", BuildConfig.BUNDLED_RUNTIME))
            .put("system", system).put("versionsStatus", if (versions == null) "unavailable" else "read-from-installed-runtime")
            .put("versions", JSONObject().also { result -> versions?.forEach { (name, value) -> result.put(name, safe(value, 256)) } })
            .put("manager", manager).put("network", network).put("services", services).put("interruptedOperations", interrupted)
            .put("scope", JSONObject().put("businessFilesIncluded", false).put("qqSessionFilesIncluded", false)
                .put("deviceIdentifiersIncluded", false).put("recognizedSecretsRedacted", true).put("logSourceBytesPerFile", LOG_FILE_LIMIT)
                .put("logSourceFilesPerCategory", 3).put("notice", NOTICE))
    }

    private fun prepareStatus(): JSONObject {
        fun treeBytes(file: File): Long =
            if (!file.exists()) 0L
            else if (file.isFile) file.length()
            else file.walkTopDown().filter { it.isFile }.map { it.length() }.sum()
        val snow = File(context.filesDir, "manager/extensions/snowluma")
        val trees = JSONObject()
        listOf("runtime", "runtime.installing", "runtime.previous").forEach { name ->
            val path = File(snow, name)
            trees.put(name, JSONObject()
                .put("exists", path.exists())
                .put("bytes", treeBytes(path))
                .put("hasMarker", File(path, ".bigfish-runtime.json").isFile))
        }
        val versions = File(context.filesDir, "persistent/home/.config/QQ/versions/config.json")
        val versionFields = JSONObject()
        DurableFiles.read(versions)?.let { document ->
            listOf("curVersion", "currentVersion", "prevVersion", "onErrorVersions").forEach { key ->
                if (document.has(key)) versionFields.put(key, document.get(key))
            }
        }
        return JSONObject()
            .put("snowluma", trees)
            .put("qqVersionLock", JSONObject()
                .put("enabled", QqHotUpdateGuard.lockEnabled(context))
                .put("pinned", QqHotUpdateGuard.pinnedVersion(context)))
            .put("qqHotUpdateConfig", if (versionFields.length() == 0) JSONObject.NULL else versionFields)
    }

    companion object {
        private const val LOG_FILE_LIMIT = 512 * 1024
        private const val MAX_LOG_OUTPUT = 8L * 1024 * 1024
        private const val MAX_ARCHIVE = 40L * 1024 * 1024
        private const val RESERVE = 64L * 1024 * 1024
        val NOTICE get() = AppText.get(R.string.ui_diagnostics_include_device_model_system_and_component_versions_runtime) +
            AppText.get(R.string.ui_configuration_files_databases_plugins_qq_login_session_files_and) +
            AppText.get(R.string.ui_only_recognized_credentials_and_login_qr_codes_are_hidden) +
            AppText.get(R.string.ui_up_to_two_historical_logs_and_the_current_log) +
            AppText.get(R.string.ui_this_file_is_for_troubleshooting_and_cannot_restore_data)
    }
}
