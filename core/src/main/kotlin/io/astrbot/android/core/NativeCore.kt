package io.astrbot.android.core

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** Required native kernels; a missing/incompatible APK library fails visibly. */
object NativeCore {
    init {
        System.loadLibrary("whaletalk_core")
        check(abiVersion() == 1) { "Incompatible WhaleTalk native core" }
    }

    fun ensureLoaded() = Unit

    @JvmStatic external fun abiVersion(): Int
    @JvmStatic private external fun createTask(): Long
    @JvmStatic private external fun cancelTask(id: Long)
    @JvmStatic private external fun releaseTask(id: Long)

    /** Cancellation reaches the native loop while its IO thread is still occupied. */
    suspend fun <T> withTask(block: (Long) -> T): T = withContext(Dispatchers.IO) {
        suspendCancellableCoroutine { continuation ->
            val id = createTask()
            continuation.invokeOnCancellation { cancelTask(id) }
            try {
                continuation.resume(block(id))
            } catch (failure: Exception) {
                continuation.resumeWithException(failure)
            } finally {
                releaseTask(id)
            }
        }
    }
}
