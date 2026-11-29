package io.astrbot.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.astrbot.android.core.NativeCore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class NativeCoreInstrumentedTest {
    @Test fun apkLoadsRealRustLibraryAndCancelsNativeTaskWithoutLosingCancellation() = runBlocking {
        assertEquals(1, NativeCore.abiVersion())
        assertEquals("registered", NativeCore.withTask { "registered" })
        val started = CompletableDeferred<Unit>()
        val unblock = java.util.concurrent.CountDownLatch(1)
        val operation = async(Dispatchers.Default) {
            NativeCore.withTask {
                started.complete(Unit)
                check(unblock.await(10, java.util.concurrent.TimeUnit.SECONDS))
                "late result"
            }
        }
        withTimeout(10_000) { started.await() }
        operation.cancel()
        unblock.countDown()
        try {
            operation.await()
            throw AssertionError("Native task discarded coroutine cancellation")
        } catch (_: CancellationException) {
            assertTrue(operation.isCancelled)
        }
        // A completed task must not retain a cancelled token for its successor.
        assertEquals("next task", NativeCore.withTask { "next task" })
    }
}
