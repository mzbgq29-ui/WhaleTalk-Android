package io.astrbot.android.core

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.nio.file.Files

class RotatingLogTest {
    private fun reference(file: File, lines: Int): String {
        val tail = ArrayDeque<String>()
        file.useLines { source ->
            source.forEach { line -> tail.addLast(line); if (tail.size > lines) tail.removeFirst() }
        }
        return SecretRedactor.redact(tail.joinToString("\n"))
    }

    @Test fun tailMatchesFullScanForLineEndingsAndEmptyLines() {
        val directory = Files.createTempDirectory("log-tail-lines").toFile()
        try {
            val log = RotatingLog(directory, "manager")
            val file = File(directory, "manager.log")
            assertEquals("暂无日志", log.tail())
            val texts = listOf("", "one", "\n", "\r", "\r\n", "\n\n", "one\n\n", "one\n\r") +
                listOf("\n", "\r", "\r\n").flatMap { ending ->
                    val text = listOf("第一行🙂", "", "password: fixture-secret", "最后一行鲸语").joinToString(ending)
                    listOf(text, text + ending, text + ending + ending)
                } + "first\r\nsecond\rthird\n\r\nfourth\r"
            for (text in texts) {
                file.writeText(text)
                for (count in listOf(1, 2, 3, 4, 160, 1000)) {
                    assertEquals("count=$count text=${text.replace("\r", "\\r").replace("\n", "\\n")}",
                        reference(file, count), log.tail(count))
                }
            }
        } finally { directory.deleteRecursively() }
    }

    @Test fun tailPreservesUtf8AndCrLfAcrossReadBoundaries() {
        val directory = Files.createTempDirectory("log-tail-boundaries").toFile()
        try {
            val log = RotatingLog(directory, "manager")
            val file = File(directory, "manager.log")
            for (padding in listOf(8190, 8191, 8192, 8193, 16383, 16384)) {
                file.writeText("older\r\n边界🙂\r\n" + "x".repeat(padding) + "\r\n末尾鲸鱼🙂\r\n")
                for (count in listOf(1, 2, 3, 4, 160)) {
                    assertEquals("padding=$padding count=$count", reference(file, count), log.tail(count))
                }
            }
        } finally { directory.deleteRecursively() }
    }

    @Test fun tailNeverCutsCredentialLabelsFromLongLines() {
        val directory = Files.createTempDirectory("log-tail-secrets").toFile()
        try {
            val log = RotatingLog(directory, "manager")
            val file = File(directory, "manager.log")
            val secret = "sensitive-" + "z".repeat(24_000)
            val older = (1..7000).joinToString("\n") { "旧日志 $it 🙂" }
            for (ending in listOf("", "\n", "\r\n", "\r")) {
                file.writeText(older + "\npassword: $secret" + ending)
                for (count in listOf(1, 2, 160, 1000)) {
                    val result = log.tail(count)
                    assertEquals(reference(file, count), result)
                    assertFalse(result.contains("sensitive-"))
                    assertTrue(result.endsWith("password: [已隐藏]"))
                }
            }
        } finally { directory.deleteRecursively() }
    }

    @Test fun tailDoesNotCacheStaleContentAcrossAppendAndRotation() {
        val directory = Files.createTempDirectory("log-tail-rotation").toFile()
        try {
            val log = RotatingLog(directory, "manager", maxBytes = 256)
            for (index in 1..80) {
                log.append("鲸语日志 $index " + "x".repeat(40))
                val file = File(directory, "manager.log")
                assertEquals(reference(file, 3), log.tail(3))
            }
        } finally { directory.deleteRecursively() }
    }

    @Test fun nativeTailRetainsJavaMalformedUtf8DecodingAndWholeLineRedaction() {
        val directory = Files.createTempDirectory("log-tail-malformed").toFile()
        try {
            val log = RotatingLog(directory, "manager")
            val file = File(directory, "manager.log")
            file.writeBytes("older\npassword: private-".toByteArray() +
                byteArrayOf(0xff.toByte(), 0xed.toByte(), 0xa0.toByte(), 0x80.toByte()) +
                "\r\n末尾".toByteArray() + byteArrayOf(0xf0.toByte(), 0x9f.toByte()) + "\n".toByteArray())
            for (count in listOf(1, 2, 3, 160)) {
                val actual = log.tail(count)
                assertEquals(reference(file, count), actual)
                assertFalse(actual.contains("private-"))
            }
        } finally { directory.deleteRecursively() }
    }

    @Test fun tailRefusesSymlinkedFileAndDirectory() {
        val outer = Files.createTempDirectory("log-tail-symlink").toFile()
        try {
            val secret = File(outer, "outside.log").apply { writeText("sensitive-data\n") }
            val dir = File(outer, "logs").apply { mkdirs() }
            Files.createSymbolicLink(File(dir, "manager.log").toPath(), secret.toPath())
            val log = RotatingLog(dir, "manager")
            assertEquals("[日志文件为链接，已省略]", log.tail(10))

            val linkDir = File(outer, "linked-logs")
            Files.createSymbolicLink(linkDir.toPath(), dir.toPath())
            val dirLog = RotatingLog(linkDir, "manager")
            assertEquals("[日志目录为链接，已省略]", dirLog.tail(10))
        } finally { outer.deleteRecursively() }
    }
}
