package io.astrbot.android.core

import java.io.File

/** Whole-tree jobs cross JNI once; file buffers, hashing and traversal stay in Rust. */
object NativeFiles {
    const val LOCAL = 0
    const val PORTABLE = 1
    const val SHARED = 2

    suspend fun scan(root: File, mode: Int): String {
        NativeCore.ensureLoaded()
        require(mode in LOCAL..SHARED)
        return NativeCore.withTask { scanNative(root.absolutePath, mode, it) }
    }

    suspend fun copyTree(source: File, destination: File) {
        NativeCore.ensureLoaded()
        NativeCore.withTask { copyTreeNative(source.absolutePath, destination.absolutePath, it) }
    }

    @JvmStatic private external fun scanNative(root: String, mode: Int, cancellation: Long): String
    @JvmStatic private external fun copyTreeNative(source: String, destination: String, cancellation: Long)
}
