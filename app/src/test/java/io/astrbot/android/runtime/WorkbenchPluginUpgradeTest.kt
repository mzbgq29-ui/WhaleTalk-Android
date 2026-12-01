package io.astrbot.android.runtime

import android.app.Application
import android.system.Os
import android.system.OsConstants
import io.astrbot.android.AppText
import io.astrbot.android.fishDiaryDays
import io.astrbot.android.isFishLetterRunning
import io.astrbot.android.readFishLetters
import java.io.File
import java.io.FileDescriptor
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.nio.channels.FileChannel
import java.nio.file.StandardOpenOption
import java.security.MessageDigest
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, shadows = [WorkbenchPluginUpgradeTest.DirectorySync::class])
class WorkbenchPluginUpgradeTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private val plugin get() = File(context.filesDir, "persistent/astrbot/data/plugins/astrbot_plugin_whaletalk_workbench")
    private val marker get() = File(plugin, ".android-manager-owned.json")
    private val legacy = listOf("main.py", "tasks.py", "bili.py", "metadata.yaml")
    private val managed = legacy + listOf("letters.py", "douyin.py")

    @Before fun setUpAppText() {
        AppText.initialize(context)
    }

    @Test fun upgradesV190MarkerAndPreservesWorkbenchState() {
        installLegacy()
        val manager = File(context.filesDir, "persistent/manager")
        val history = File(manager, "workbench/bilibili-history.json")
        history.parentFile!!.mkdirs()
        history.writeText("""["BV1234567890"]""")
        val setup = File(manager, "bigfish-setup.json").apply { writeText("""{"owner":"123456"}""") }
        val qqProfile = File(context.filesDir, "persistent/napcat/config/onebot11.json")
        qqProfile.parentFile!!.mkdirs()
        qqProfile.writeText("qq profile fixture")

        OneBotObservation(context).prepareLaunch()
        assertUpdated()
        assertEquals("""["BV1234567890"]""", history.readText())
        assertEquals("""{"owner":"123456"}""", setup.readText())
        assertEquals("qq profile fixture", qqProfile.readText())
    }

    @Test fun resumesInterruptedUpgradeAndKeepsUserEdits() {
        val previous = installLegacy()
        val target = JSONObject().apply {
            for (name in managed) put(name, sha(asset(name)))
        }
        marker.writeText(JSONObject().put("previous", previous).put("pending", target).toString())
        File(plugin, "main.py").writeBytes(asset("main.py"))
        OneBotObservation(context).prepareLaunch()
        assertUpdated()

        File(plugin, "letters.py").writeText("edited locally")
        OneBotObservation(context).prepareLaunch()
        assertEquals("edited locally", File(plugin, "letters.py").readText())
    }

    @Test fun leavesUnownedNewAssetInPlace() {
        val previous = installLegacy()
        File(plugin, "letters.py").writeText("user file")
        OneBotObservation(context).prepareLaunch()
        assertEquals("user file", File(plugin, "letters.py").readText())
        assertEquals(previous.getString("main.py"), sha(File(plugin, "main.py").readBytes()))
    }

    @Test fun inboxLoadsOnlyMatchingOwnerAndCanonicalSource() {
        val directory = File(context.filesDir, "letters").apply { mkdirs() }
        val video = "BV1234567890"
        fun writeLetter(n: String, owner: String, time: Long, url: String = "https://www.bilibili.com/video/$video") {
            val id = n.repeat(64)
            File(directory, "$id.json").writeText(
                JSONObject().put("id", id).put("schema", 1).put("owner", owner).put("platform", "bilibili")
                    .put("videoId", video).put("url", url).put("title", "标题").put("author", "作者")
                    .put("body", "短评").put("createdAtMs", time).put("visual", "no_snapshot")
                    .put("thumbnail", false).put("delivery", "uncertain").toString(),
            )
        }
        writeLetter("a", "123456", 1)
        writeLetter("b", "654321", 2)
        writeLetter("c", "123456", 3, "https://example.com/video/$video")
        writeLetter("d", "123456", 4)
        val letters = readFishLetters(File(directory.path), "123456")
        assertEquals(listOf(4L, 1L), letters.map { it.createdAt })
        assertTrue(letters.all { it.thumbnail == null && it.delivery == "uncertain" })

        val midnight = Instant.parse("2026-12-01T16:00:00Z").toEpochMilli()
        val entries = listOf(letters[0].copy(createdAt = midnight), letters[1].copy(createdAt = midnight - 1))
        val days = fishDiaryDays(entries, ZoneId.of("Asia/Shanghai"))
        assertEquals(listOf(LocalDate.parse("2026-12-02"), LocalDate.parse("2026-12-01")), days.keys.toList())
        assertEquals(entries, days.values.flatten())
    }

    @Test fun fishBrowsingNeedsFreshStatusForCurrentOwner() {
        val status = File(context.filesDir, "status.json")
        val now = 1_800_000_000_000L
        val record = JSONObject().put("state", "运行中").put("updatedAtMs", now).put("letterOwner", "123456")
        status.writeText(record.toString())
        assertTrue(isFishLetterRunning(status, "123456", now))
        assertFalse(isFishLetterRunning(status, "654321", now))
        assertFalse(isFishLetterRunning(status, "123456", now + 120_001))
        assertFalse(isFishLetterRunning(status, "123456", now - 1))
        status.writeText(record.put("state", "已停止").toString())
        assertFalse(isFishLetterRunning(status, "123456", now))
        status.writeText("""{"state":"运行中"}""")
        assertFalse(isFishLetterRunning(status, "123456", now))
    }

    @Test fun inboxLoadsDouyinHotTopicsOnlyWithCanonicalSearchLinks() {
        val directory = File(context.filesDir, "douyin-letters").apply { mkdirs() }
        val title = "春日养鱼"
        val query = URLEncoder.encode(title, StandardCharsets.UTF_8.name())
        fun writeTopic(n: String, topicId: String, url: String) {
            val id = n.repeat(64)
            File(directory, "$id.json").writeText(
                JSONObject().put("id", id).put("schema", 2).put("owner", "123456")
                    .put("platform", "douyin").put("contentType", "hot_topic").put("topicId", topicId)
                    .put("url", url).put("title", title).put("author", "抖音热榜")
                    .put("body", "这个话题最近很热").put("createdAtMs", n.first().code.toLong())
                    .put("visual", "trend_only").put("thumbnail", false).put("delivery", "sent").toString(),
            )
        }
        writeTopic("a", "topic_01", "https://www.douyin.com/search?keyword=$query")
        writeTopic("b", "topic_02", "https://evil.example/search?keyword=$query")
        writeTopic("c", "topic_03", "https://www.douyin.com/search?keyword=$query&redirect=https://evil.example")
        writeTopic("d", "../bad", "https://www.douyin.com/search?keyword=$query")
        val letters = readFishLetters(directory, "123456")
        assertEquals(listOf("a".repeat(64)), letters.map { it.id })
        assertEquals("douyin", letters.single().platform)
        assertEquals("hot_topic", letters.single().contentType)
        assertNull(letters.single().thumbnail)
        assertEquals("https://www.douyin.com/search?keyword=$query", letters.single().url)
    }

    private fun installLegacy(): JSONObject {
        check(plugin.mkdirs())
        val previous = JSONObject()
        for (name in legacy) {
            val content = "v1.9.0 $name".toByteArray()
            File(plugin, name).writeBytes(content)
            previous.put(name, sha(content))
        }
        marker.writeText(previous.toString())
        return previous
    }

    private fun assertUpdated() {
        val installed = JSONObject(marker.readText())
        for (name in managed) {
            assertArrayEquals(asset(name), File(plugin, name).readBytes())
            assertEquals(sha(asset(name)), installed.getString(name))
        }
        assertFalse(installed.has("pending"))
    }

    // Robolectric normally uses RandomAccessFile for Os.open, which rejects directories.
    @Implements(Os::class)
    class DirectorySync {
        companion object {
            private val openFiles = mutableMapOf<FileDescriptor, FileChannel>()

            @Implementation @JvmStatic fun open(path: String, flags: Int, mode: Int): FileDescriptor {
                check(flags == OsConstants.O_RDONLY && mode == 0)
                return FileDescriptor().also {
                    openFiles[it] = FileChannel.open(File(path).toPath(), StandardOpenOption.READ)
                }
            }

            @Implementation @JvmStatic fun fsync(descriptor: FileDescriptor) {
                openFiles.getValue(descriptor).force(true)
            }

            @Implementation @JvmStatic fun close(descriptor: FileDescriptor) {
                checkNotNull(openFiles.remove(descriptor)).close()
            }
        }
    }

    private fun asset(name: String) = context.assets.open("workbench/$name").use { it.readBytes() }
    private fun sha(bytes: ByteArray) = MessageDigest.getInstance("SHA-256")
        .digest(bytes).joinToString("") { "%02x".format(it) }
}
