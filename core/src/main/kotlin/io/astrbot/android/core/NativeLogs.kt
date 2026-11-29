package io.astrbot.android.core

import java.io.File

/** Complete log lines are selected in native code before Java UTF-8 decoding/redaction. */
internal object NativeLogs {
    fun tail(file: File, lines: Int): String {
        require(lines in 1..1000)
        NativeCore.ensureLoaded()
        // Decode on the JVM to retain BufferedReader's replacement semantics for old logs.
        return tailNative(file.absolutePath, lines).toString(Charsets.UTF_8)
    }

    @JvmStatic private external fun tailNative(path: String, lines: Int): ByteArray
}
