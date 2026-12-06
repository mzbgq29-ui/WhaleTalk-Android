// SPDX-License-Identifier: MIT
package io.astrbot.android.core

/** Resolves domestic-friendly glibc resolv.conf entries and validates guest machine-id values. */
object RuntimeDnsPolicy {
    private val machineIdPattern = Regex("^[0-9a-f]{32}$")
    private val ipv4Pattern = Regex("^((25[0-5]|2[0-4]\\d|1\\d\\d|[1-9]?\\d)\\.){3}(25[0-5]|2[0-4]\\d|1\\d\\d|[1-9]?\\d)$")
    private val ipv6Pattern = Regex("^[0-9a-fA-F:]+$")
    private val fallbackNameservers = listOf("119.29.29.29", "223.5.5.5", "8.8.8.8", "1.1.1.1")

    fun isValidMachineId(value: String?): Boolean {
        val normalized = value?.trim().orEmpty()
        return machineIdPattern.matches(normalized) && normalized != "0".repeat(32)
    }

    fun selectNameservers(systemDns: List<String>, maxNameservers: Int = 3): List<String> {
        require(maxNameservers in 1..3) { "glibc resolv.conf supports 1..3 nameservers" }
        val usableSystem = systemDns.mapNotNull { normalizeAddress(it) }.distinct()
        val preferredSystem = usableSystem.filter { '.' in it } + usableSystem.filter { ':' in it }
        val result = linkedSetOf<String>()
        // Preserve up to two active system DNS servers (primary + secondary/VPN) while keeping at least one domestic fallback inside glibc's MAXNS=3 limit.
        val systemCap = (maxNameservers - 1).coerceAtLeast(1)
        preferredSystem.take(systemCap).forEach { result += it }
        for (fallback in fallbackNameservers) {
            if (result.size >= maxNameservers) break
            result += fallback
        }
        return result.take(maxNameservers)
    }

    fun renderResolvConf(systemDns: List<String>, maxNameservers: Int = 3): String {
        val servers = selectNameservers(systemDns, maxNameservers)
        return buildString {
            append("# Managed by WhaleTalk\n")
            append("options timeout:2 attempts:3\n")
            for (server in servers) {
                append("nameserver ").append(server).append('\n')
            }
        }
    }

    private fun normalizeAddress(raw: String): String? {
        val stripped = raw.trim().substringBefore('%')
        if (stripped.isEmpty() || stripped.any { it.isWhitespace() || it.isISOControl() }) return null
        if (ipv4Pattern.matches(stripped)) {
            if (stripped.startsWith("127.") || stripped == "0.0.0.0") return null
            return stripped
        }
        if (':' in stripped && ipv6Pattern.matches(stripped)) {
            val lower = stripped.lowercase()
            if (lower == "::" || lower == "::1" || lower.startsWith("fe80:")) return null
            return lower
        }
        return null
    }
}
