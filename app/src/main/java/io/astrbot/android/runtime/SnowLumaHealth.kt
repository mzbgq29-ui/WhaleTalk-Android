// SPDX-License-Identifier: MIT
package io.astrbot.android.runtime

import io.astrbot.android.core.LocalEndpoint
import io.astrbot.android.core.QqState
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject

/** Normal authenticated 2.4.2 API. An HTTP page alone never means QQ is online. */
data class QqObservation(val state: QqState, val account: String? = null)

class SnowLumaHealth(private val client: OkHttpClient, private val endpoint: LocalEndpoint) {
    private class UnauthorizedException : Exception()

    private var token: String? = null
    private var until = 0L

    fun query(password: String, allowEmptyListAsUnknown: Boolean = false): QqObservation = runCatching {
        queryWithAuthRetry(password, allowEmptyListAsUnknown, retriedAuth = false)
    }.getOrElse {
        token = null
        until = 0L
        QqObservation(QqState.UNKNOWN)
    }

    private fun queryWithAuthRetry(password: String, allowEmptyListAsUnknown: Boolean, retriedAuth: Boolean): QqObservation {
        if (token == null || System.currentTimeMillis() >= until) {
            authenticate(password)
        }
        return try {
            val list = call("/api/qq-list").getJSONArray("list")
            if (list.length() == 0) {
                return QqObservation(if (allowEmptyListAsUnknown) QqState.UNKNOWN else QqState.LOGGED_OUT)
            }
            val uin = list.getJSONObject(0).getString("uin")
            check(uin.matches(Regex("[1-9][0-9]{4,19}")))
            val status = call("/api/debug/invoke", JSONObject().put("uin", uin).put("action", "get_status").put("params", JSONObject()))
            check(status.optString("status") == "ok" && status.optInt("retcode", -1) == 0)
            val data = status.getJSONObject("data")
            val online = data.optBoolean("online")
            // SnowLuma 2.4.2 exposes `good` to reflect live receive/send link health; default true if absent.
            val good = data.optBoolean("good", true)
            if (online && good) QqObservation(QqState.ONLINE, uin)
            else QqObservation(QqState.OFFLINE, uin)
        } catch (_: UnauthorizedException) {
            token = null
            until = 0L
            if (retriedAuth) return QqObservation(QqState.UNKNOWN)
            queryWithAuthRetry(password, allowEmptyListAsUnknown, retriedAuth = true)
        }
    }

    private fun authenticate(password: String) {
        val login = call("/api/login", JSONObject().put("password", password), authenticated = false)
        check(login.optBoolean("success") && !login.optBoolean("mustChangePassword"))
        token = login.getString("token")
        until = System.currentTimeMillis() + 30 * 60_000
    }

    private fun call(path: String, body: JSONObject? = null, authenticated: Boolean = true): JSONObject {
        val request = Request.Builder().url(endpoint.origin + path)
        if (authenticated) request.header("Authorization", "Bearer ${requireNotNull(token)}")
        if (body != null) request.post(body.toString().toRequestBody("application/json".toMediaType()))
        return client.newCall(request.build()).execute().use { response ->
            if (authenticated && response.code == 401) throw UnauthorizedException()
            check(response.isSuccessful)
            JSONObject(response.peekBody(256 * 1024).string())
        }
    }
}
