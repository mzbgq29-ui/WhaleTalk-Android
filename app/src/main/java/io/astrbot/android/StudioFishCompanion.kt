// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.content.Context
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.astrbot.android.runtime.BigFishSetupRepository
import java.io.File
import java.nio.file.Files
import java.nio.file.attribute.FileTime
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal data class FishCompanionState(
    val owner: String? = null,
    val letters: List<FishLetter> = emptyList(),
    val browsing: Boolean = false,
    val hasNewLetter: Boolean = false,
)

private data class InboxStamp(val owner: String, val modified: FileTime?)

internal fun isFishLetterRunning(status: File, owner: String, now: Long): Boolean {
    if (owner.isBlank() || !status.isFile || status.length() !in 1L..4096L) return false
    return runCatching {
        val data = JSONObject(status.readText())
        data.optString("state") == "运行中" && data.optString("letterOwner") == owner &&
            data.optLong("updatedAtMs") in (now - 120_000L)..now
    }.getOrDefault(false)
}

internal fun fishDiaryDays(letters: List<FishLetter>, zone: ZoneId): Map<LocalDate, List<FishLetter>> =
    letters.groupBy { Instant.ofEpochMilli(it.createdAt).atZone(zone).toLocalDate() }.toSortedMap(reverseOrder())

private fun Context.fishReadPreferences() = getSharedPreferences("fish-inbox-read", Context.MODE_PRIVATE)

internal fun markNewestFishLetterRead(context: Context, owner: String, id: String) {
    val preferences = context.fishReadPreferences()
    if (preferences.getString(owner, null) != id) preferences.edit().putString(owner, id).apply()
}

@Composable
internal fun rememberFishCompanionState(): State<FishCompanionState> {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val activity = remember { mutableStateOf(FishCompanionState()) }
    LaunchedEffect(context, lifecycle) {
        val workbench = File(context.filesDir, "persistent/manager/workbench")
        val inbox = File(workbench, "letters")
        val task = File(workbench, "status.json")
        val setup = BigFishSetupRepository(context)
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            var lastStamp: InboxStamp? = null
            var letters: List<FishLetter> = emptyList()
            while (isActive) {
                activity.value = withContext(Dispatchers.IO) {
                    val owner = setup.summary()?.optString("owner").orEmpty()
                    val modified = runCatching { Files.getLastModifiedTime(inbox.toPath()) }.getOrNull()
                    val stamp = InboxStamp(owner, modified)
                    // Each guest write replaces the JSON by rename, changing the directory timestamp.
                    if (stamp != lastStamp) {
                        letters = readFishLetters(inbox, owner)
                        lastStamp = stamp
                    }
                    val newest = letters.firstOrNull()
                    FishCompanionState(
                        owner = owner,
                        letters = letters,
                        browsing = isFishLetterRunning(task, owner, System.currentTimeMillis()),
                        hasNewLetter = newest != null && context.fishReadPreferences().getString(owner, null) != newest.id,
                    )
                }
                delay(1_200)
            }
        }
    }
    return activity
}

@Composable
internal fun StudioFishMascot(browsing: Boolean, modifier: Modifier = Modifier) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val state by lifecycle.currentStateFlow.collectAsStateWithLifecycle()
    if (browsing && !LocalReduceMotion.current && state.isAtLeast(Lifecycle.State.RESUMED)) {
        val transition = rememberInfiniteTransition(label = "fish-browsing")
        val offset by transition.animateFloat(
            initialValue = 0f,
            targetValue = -3f,
            animationSpec = infiniteRepeatable(tween(750), repeatMode = RepeatMode.Reverse),
            label = "fish-offset",
        )
        StudioMascot(modifier.graphicsLayer { translationY = offset.dp.toPx() })
    } else StudioMascot(modifier)
}
