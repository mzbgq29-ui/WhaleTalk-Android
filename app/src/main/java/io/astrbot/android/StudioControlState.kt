// SPDX-License-Identifier: MIT
package io.astrbot.android

import io.astrbot.android.core.*
import io.astrbot.android.runtime.AutoReconnectStatus

internal enum class StudioAction(val title: String) {
    WAIT("请稍候"), SETUP("开始设置"), RESUME("继续设置"), REVIEW("查看待应用配置"),
    START_BOTH("启动机器人和 QQ"), START_LOCAL("启动本机对话"), START_QQ("启动 QQ 服务"),
    PROGRESS("查看运行详情"), FIX("快速排障"), LOGIN("登录 QQ"), VERIFY("完成 QQ 验证"),
    TRY_CHAT("试发第一句话"), CHAT("继续对话"), STOP("停止服务"),
}

internal data class StudioSignal(val text: String, val tone: StudioBadgeTone = StudioBadgeTone.NEUTRAL)

/** A live process, a signed-in QQ account and a working message route are distinct states. */
internal data class StudioControlState(
    val engine: StudioSignal,
    val connection: StudioSignal,
    val summary: StudioSignal,
    val home: StudioAction,
    val management: StudioAction,
    val active: Boolean,
    val needsSetup: Boolean,
    val showHelp: Boolean,
)

internal val ServiceStatus.confirmed: Boolean
    get() = process == ProcessState.RUNNING && health == HealthState.AVAILABLE

internal val ServiceStatus.signedIn: Boolean get() = confirmed && qq == QqState.ONLINE
internal fun ServiceStatus.connectedTo(engine: ServiceStatus): Boolean =
    signedIn && oneBot == OneBotState.CONNECTED && engine.confirmed

private fun ServiceStatus.signal(): StudioSignal = when {
    process == ProcessState.CRASHED && retryPending && desiredRunning -> StudioSignal("等待重启", StudioBadgeTone.BUSY)
    process == ProcessState.CRASHED -> StudioSignal("异常退出", StudioBadgeTone.WARN)
    process == ProcessState.STOPPING -> StudioSignal("正在停止", StudioBadgeTone.BUSY)
    process == ProcessState.STOPPED && !desiredRunning -> StudioSignal("未启动")
    process == ProcessState.STOPPED -> StudioSignal("等待恢复", StudioBadgeTone.BUSY)
    process == ProcessState.RUNNING && health == HealthState.UNRESPONSIVE -> StudioSignal("无响应", StudioBadgeTone.WARN)
    !ready -> StudioSignal("启动中", StudioBadgeTone.BUSY)
    health == HealthState.DISABLED -> StudioSignal("接口关闭", StudioBadgeTone.WARN)
    health == HealthState.RECHECKING -> StudioSignal("复查中", StudioBadgeTone.BUSY)
    else -> StudioSignal("已就绪", StudioBadgeTone.OK)
}

internal fun studioControls(
    bot: ServiceStatus,
    qq: ServiceStatus,
    loaded: Boolean,
    prepared: Boolean,
    configured: Boolean,
    ownerSaved: Boolean,
    pending: Boolean,
    hasChat: Boolean,
    reconnect: AutoReconnectStatus,
): StudioControlState {
    fun ServiceStatus.active() = desiredRunning || (process != ProcessState.STOPPED && process != ProcessState.CRASHED)
    val active = bot.active() || qq.active()
    val needsSetup = !prepared || !configured
    val engine = bot.signal()
    val qqProcess = qq.signal()
    val connection = when {
        !qq.confirmed -> if (!ownerSaved && !qq.desiredRunning && qq.process == ProcessState.STOPPED) StudioSignal("可选") else qqProcess
        qq.qq == QqState.VERIFICATION_REQUIRED -> StudioSignal("待验证", StudioBadgeTone.WARN)
        qq.qq == QqState.LOGGED_OUT -> StudioSignal("待登录", StudioBadgeTone.BUSY)
        qq.connectedTo(bot) -> StudioSignal("已连通", StudioBadgeTone.OK)
        reconnect.exhausted -> StudioSignal("重连暂停", StudioBadgeTone.WARN)
        reconnect.delayMillis != null -> StudioSignal("等待重连", StudioBadgeTone.BUSY)
        qq.qq == QqState.OFFLINE -> StudioSignal("已掉线", StudioBadgeTone.WARN)
        qq.qq != QqState.ONLINE -> StudioSignal("确认登录中", StudioBadgeTone.BUSY)
        !bot.confirmed -> StudioSignal("等待引擎", StudioBadgeTone.BUSY)
        qq.oneBot == OneBotState.DISCONNECTED -> StudioSignal("通道断开", StudioBadgeTone.WARN)
        qq.oneBot == OneBotState.UNCONFIGURED -> StudioSignal("通道未配置", StudioBadgeTone.WARN)
        else -> StudioSignal("等待通道", StudioBadgeTone.BUSY)
    }
    val login = qq.confirmed && (qq.qq == QqState.LOGGED_OUT || qq.qq == QqState.VERIFICATION_REQUIRED ||
        (qq.qq == QqState.OFFLINE && reconnect.delayMillis == null && !reconnect.exhausted))
    val issue = engine.tone == StudioBadgeTone.WARN || connection.tone == StudioBadgeTone.WARN
    val summary = when {
        !loaded -> StudioSignal("读取中", StudioBadgeTone.BUSY)
        engine.tone == StudioBadgeTone.WARN -> StudioSignal("引擎异常", StudioBadgeTone.WARN)
        connection.tone == StudioBadgeTone.OK -> StudioSignal("QQ 在线", StudioBadgeTone.OK)
        login || issue -> StudioSignal("QQ " + connection.text, connection.tone)
        engine.tone == StudioBadgeTone.OK -> StudioSignal("本机就绪", StudioBadgeTone.OK)
        active -> if (bot.process == ProcessState.STOPPED && !bot.desiredRunning) StudioSignal("仅 QQ 运行") else engine
        else -> StudioSignal("未启动")
    }
    val primary = when {
        !loaded -> StudioAction.WAIT
        !prepared -> StudioAction.SETUP
        pending -> StudioAction.REVIEW
        !configured -> StudioAction.RESUME
        bot.confirmed -> if (hasChat) StudioAction.CHAT else StudioAction.TRY_CHAT
        engine.tone == StudioBadgeTone.WARN -> StudioAction.FIX
        bot.desiredRunning || bot.process != ProcessState.STOPPED -> StudioAction.PROGRESS
        ownerSaved && !active -> StudioAction.START_BOTH
        else -> StudioAction.START_LOCAL
    }
    val management = when {
        !loaded || needsSetup || pending -> primary
        engine.tone == StudioBadgeTone.WARN -> StudioAction.FIX
        !bot.confirmed -> primary
        login && qq.qq == QqState.VERIFICATION_REQUIRED -> StudioAction.VERIFY
        login -> StudioAction.LOGIN
        issue -> StudioAction.FIX
        ownerSaved && !qq.desiredRunning && qq.process == ProcessState.STOPPED -> StudioAction.START_QQ
        qq.active() && connection.tone == StudioBadgeTone.BUSY -> StudioAction.PROGRESS
        else -> StudioAction.STOP
    }
    return StudioControlState(engine, connection, summary, primary, management, active, needsSetup,
        issue || (active && (!bot.confirmed || (qq.desiredRunning && connection.tone != StudioBadgeTone.OK))))
}
