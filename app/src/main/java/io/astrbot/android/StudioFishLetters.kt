// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.astrbot.android.runtime.BigFishSetupRepository
import java.io.File
import java.nio.file.Files
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

private val letterId = Regex("[a-f0-9]{64}")
private val bilibiliId = Regex("BV[0-9A-Za-z]{10}")

internal data class FishLetter(
    val id: String,
    val title: String,
    val author: String,
    val url: String,
    val body: String,
    val createdAt: Long,
    val thumbnail: File?,
    val visual: String,
    val delivery: String,
)

internal fun readFishLetters(directory: File, owner: String): List<FishLetter> {
    if (owner.isBlank() || !directory.isDirectory || Files.isSymbolicLink(directory.toPath())) return emptyList()
    return directory.listFiles().orEmpty().mapNotNull { file ->
        val id = file.nameWithoutExtension
        if (file.extension != "json" || !letterId.matches(id) || Files.isSymbolicLink(file.toPath()) ||
            !file.isFile || file.length() !in 1L..8192L) return@mapNotNull null
        runCatching {
            val data = JSONObject(file.readText())
            require(data.getInt("schema") == 1 && data.getString("id") == id)
            require(data.getString("owner") == owner && data.getString("platform") == "bilibili")
            val video = data.getString("videoId")
            val url = "https://www.bilibili.com/video/$video"
            require(bilibiliId.matches(video) && data.getString("url") == url)
            val thumbnail = File(directory, "$id.jpg").takeIf {
                data.optBoolean("thumbnail") && !Files.isSymbolicLink(it.toPath()) &&
                    it.isFile && it.length() in 1L..512_000L
            }
            FishLetter(
                id, data.getString("title"), data.getString("author"), url, data.getString("body"),
                data.getLong("createdAtMs"), thumbnail, data.getString("visual"), data.getString("delivery"),
            )
        }.getOrNull()
    }.sortedByDescending { it.createdAt }
}

@Composable
internal fun StudioFishLetters(dockInset: Dp) {
    val context = LocalContext.current
    val directory = remember(context) { File(context.filesDir, "persistent/manager/workbench/letters") }
    var revision by remember { mutableIntStateOf(0) }
    var owner by remember { mutableStateOf<String?>(null) }
    var letters by remember { mutableStateOf<List<FishLetter>>(emptyList()) }
    var linkError by remember { mutableStateOf(false) }
    val uriHandler = LocalUriHandler.current
    LaunchedEffect(directory, revision) {
        val (configuredOwner, cards) = withContext(Dispatchers.IO) {
            val id = BigFishSetupRepository(context).summary()?.optString("owner").orEmpty()
            id to readFishLetters(directory, id)
        }
        owner = configuredOwner
        letters = cards
    }
    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = dockInset + 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            StudioCard {
                val status = when {
                    owner == null -> "正在读取来信…"
                    owner.isNullOrBlank() -> "请先在初次设置中绑定主人 QQ。"
                    letters.isEmpty() -> "在主人 QQ 私聊中说「鱼鱼，去 B 站逛逛，挑一条我会喜欢的」。"
                    else -> "按时间排列，共 ${letters.size} 封。"
                }
                Text(status, style = MaterialTheme.typography.bodyMedium)
                if (!owner.isNullOrBlank()) TextButton(onClick = { revision++ }) { Text("刷新") }
                if (linkError) Text("未能打开视频，请检查浏览器或 B 站客户端。")
            }
        }
        items(letters, key = { it.id }) { letter ->
            FishLetterCard(letter) {
                linkError = runCatching { uriHandler.openUri(letter.url) }.isFailure
            }
        }
    }
}

@Composable
private fun FishLetterCard(letter: FishLetter, openVideo: () -> Unit) {
    val date = remember(letter.createdAt) { DateFormat.getDateTimeInstance().format(Date(letter.createdAt)) }
    val delivery = when (letter.delivery) {
        "sent" -> "QQ 已确认"
        "uncertain" -> "QQ 回执未确认"
        "failed" -> "QQ 投递失败"
        else -> "仅保存到本机"
    }
    var image by remember(letter.thumbnail) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(letter.thumbnail) {
        val file = letter.thumbnail ?: return@LaunchedEffect
        image = withContext(Dispatchers.IO) { BitmapFactory.decodeFile(file.path)?.asImageBitmap() }
    }
    StudioCard(letter.title, "B 站 · ${letter.author} · $date") {
        image?.let {
            Image(bitmap = it, contentDescription = "视频快照", modifier = Modifier.fillMaxWidth())
        }
        Text(letter.body)
        val source = when (letter.visual) {
            "analyzed" -> "短评参考了视频快照"
            "metadata_only" -> "短评依据标题"
            else -> "仅取得视频标题与作者"
        }
        Text("$source · $delivery", style = MaterialTheme.typography.bodySmall)
        TextButton(onClick = openVideo) { Text("打开原视频") }
    }
}
