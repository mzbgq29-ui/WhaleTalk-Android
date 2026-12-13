// SPDX-License-Identifier: MIT
package io.astrbot.android.core

import java.net.URI

/** Validated setup values. Never use data-class toString(): it would disclose the API key. */
class BigFishInput(
    owner: String,
    endpoint: String,
    model: String,
    key: String,
    friends: String = "",
    groups: String = "",
    val options: BigFishOptions = BigFishOptions(),
    customHeaders: Map<String, String> = emptyMap(),
) {
    val owner = owner.trim().also { require(it.isEmpty() || it.matches(Regex("[1-9][0-9]{4,19}"))) { "请填写主人的 QQ 号，不是机器人的小号" } }
    val endpoint = normalizeEndpoint(endpoint)
    val model = model.trim().also { require(it.length in 1..160 && it.none(Char::isISOControl)) { "请填写有效的模型名称" } }
    val key = key.trim().also { require(it.length in 8..8192 && it.none { c -> c.isWhitespace() || c.isISOControl() }) { "请填写完整的 API Key" } }
    val friends = (parseIds(friends) + this.owner).filter(String::isNotBlank).distinct()
    val groups = parseIds(groups)
    val customHeaders: Map<String, String> = normalizeHeaders(customHeaders)
    override fun toString() = "BigFishInput([private])"

    companion object {
        private val headerNamePattern = Regex("[!#$%&'*+\\-.^_`|~0-9A-Za-z]{1,128}")
        private val forbiddenHeaders = setOf(
            "authorization",
            "host",
            "content-length",
            "content-type",
            "transfer-encoding",
            "connection",
            "proxy-authorization",
        )

        fun normalizeEndpoint(raw: String): String {
            val text = raw.trim().removeSuffix("/").removeSuffix("/chat/completions")
            val uri = runCatching { URI(text) }.getOrNull()
            require(uri != null && uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.rawUserInfo == null &&
                (uri.port == -1 || uri.port in 1..65535) && uri.rawQuery == null && uri.rawFragment == null && text.length <= 1000 && text.none(Char::isISOControl)) {
                "接口地址须为 HTTPS，不能带密钥、查询参数或账号密码"
            }
            return text
        }
        fun parseIds(raw: String): List<String> {
            require(raw.length <= 4096) { "QQ 号或群号列表过长" }
            val values = raw.trim().split(Regex("[\\s,，;；]+" )).filter(String::isNotBlank).distinct()
            require(values.size <= 100 && values.all { it.matches(Regex("[1-9][0-9]{4,19}")) }) { "QQ 号或群号格式不正确，请用逗号分隔" }
            return values
        }
        fun normalizeHeaders(headers: Map<String, String>): Map<String, String> {
            if (headers.isEmpty()) return emptyMap()
            require(headers.size <= 20) { "自定义请求头最多填写 20 项" }
            val result = LinkedHashMap<String, String>(headers.size)
            val seen = HashSet<String>(headers.size)
            for ((rawName, rawValue) in headers) {
                val name = rawName.trim()
                val value = rawValue.trim()
                require(headerNamePattern.matches(name)) { "自定义请求头名称格式不正确：$name" }
                val lower = name.lowercase()
                require(lower !in forbiddenHeaders) { "请勿在自定义请求头中覆盖 $name" }
                require(seen.add(lower)) { "自定义请求头存在重复项：$name" }
                require(value.length in 1..2048 && value.none { it == '\r' || it == '\n' || it.isISOControl() }) {
                    "自定义请求头 $name 的值不能为空或包含非法字符"
                }
                result[name] = value
            }
            return result
        }
        fun parseHeaders(raw: String): Map<String, String> {
            require(raw.length <= 16384) { "自定义请求头内容过长" }
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) return emptyMap()
            val parsed = if (trimmed.startsWith("{")) parseJsonHeaders(trimmed) else parseLineHeaders(trimmed)
            return normalizeHeaders(parsed)
        }
        fun formatHeaders(headers: Map<String, String>): String =
            headers.entries.joinToString("\n") { (name, value) -> "$name: $value" }

        private fun parseLineHeaders(text: String): Map<String, String> {
            val result = LinkedHashMap<String, String>()
            val seen = HashSet<String>()
            for (line in text.lineSequence()) {
                val item = line.trim()
                if (item.isEmpty()) continue
                val colon = item.indexOf(':')
                require(colon > 0) { "自定义请求头每行请按 Name: Value 格式填写，或填写 JSON 对象" }
                val name = item.substring(0, colon).trim()
                val value = item.substring(colon + 1).trim()
                require(seen.add(name.lowercase())) { "自定义请求头存在重复项：$name" }
                result[name] = value
            }
            return result
        }

        private fun parseJsonHeaders(text: String): Map<String, String> {
            var pos = 0
            fun skipWs() { while (pos < text.length && text[pos].isWhitespace()) pos++ }
            fun readString(): String {
                require(pos < text.length && text[pos] == '"') { "自定义请求头 JSON 格式不正确，键和值必须为字符串" }
                pos++
                val out = StringBuilder()
                while (pos < text.length) {
                    val ch = text[pos++]
                    when (ch) {
                        '"' -> return out.toString()
                        '\\' -> {
                            require(pos < text.length) { "自定义请求头 JSON 转义不完整" }
                            when (val esc = text[pos++]) {
                                '"', '\\', '/' -> out.append(esc)
                                'b' -> out.append('\b')
                                'f' -> out.append('\u000C')
                                'n' -> out.append('\n')
                                'r' -> out.append('\r')
                                't' -> out.append('\t')
                                'u' -> {
                                    require(pos + 4 <= text.length) { "自定义请求头 JSON Unicode 转义不完整" }
                                    val hex = text.substring(pos, pos + 4)
                                    val code = hex.toIntOrNull(16) ?: throw IllegalArgumentException("自定义请求头 JSON Unicode 转义无效")
                                    out.append(code.toChar())
                                    pos += 4
                                }
                                else -> throw IllegalArgumentException("自定义请求头 JSON 包含不支持的转义")
                            }
                        }
                        else -> {
                            require(!ch.isISOControl()) { "自定义请求头 JSON 包含非法控制字符" }
                            out.append(ch)
                        }
                    }
                }
                throw IllegalArgumentException("自定义请求头 JSON 字符串未闭合")
            }
            skipWs()
            require(pos < text.length && text[pos] == '{') { "自定义请求头 JSON 须为对象格式" }
            pos++
            skipWs()
            val result = LinkedHashMap<String, String>()
            val seen = HashSet<String>()
            if (pos < text.length && text[pos] == '}') {
                pos++
                skipWs()
                require(pos == text.length) { "自定义请求头 JSON 末尾有多余内容" }
                return result
            }
            while (true) {
                skipWs()
                val key = readString()
                skipWs()
                require(pos < text.length && text[pos] == ':') { "自定义请求头 JSON 缺少冒号" }
                pos++
                skipWs()
                val value = readString()
                require(seen.add(key.lowercase())) { "自定义请求头存在重复项：$key" }
                result[key] = value
                skipWs()
                require(pos < text.length) { "自定义请求头 JSON 未闭合" }
                when (text[pos++]) {
                    ',' -> continue
                    '}' -> break
                    else -> throw IllegalArgumentException("自定义请求头 JSON 缺少逗号或右括号")
                }
            }
            skipWs()
            require(pos == text.length) { "自定义请求头 JSON 末尾有多余内容" }
            return result
        }
    }
}
