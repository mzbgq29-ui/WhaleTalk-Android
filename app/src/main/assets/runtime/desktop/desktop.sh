#!/bin/bash
set -eu
desktop_root=/manager/extensions/desktop
export DISPLAY=:20
export XAUTHORITY="$desktop_root/Xauthority"
desktop_geometry="${BIGFISH_DESKTOP_GEOMETRY:-1280x800}"
case "$desktop_geometry" in 720x960|1280x800) ;; *) echo 'desktop: unsupported display size' >&2; exit 1 ;; esac
test -s "$desktop_root/vnc.passwd"
test -s "$XAUTHORITY"
if test -n "${ASTRBOT_DESKTOP_SESSION:-}"; then
    python3 "$desktop_root/processes.py" register desktop --session "$ASTRBOT_DESKTOP_SESSION" --leader "$$"
fi
mkdir -p "$desktop_root/logs" "$desktop_root/desktop-home/.fluxbox"
if ! test -f "$desktop_root/desktop-home/.fluxbox/init"; then
    printf '%s\n' 'session.screen0.rootCommand: /bin/true' 'session.screen0.workspaces: 1' > "$desktop_root/desktop-home/.fluxbox/init"
fi
# Ubuntu's default theme tries to launch an optional wallpaper setter. A neutral
# overlay keeps a minimal desktop from showing a missing-wallpaper-tool dialog.
printf '%s\n' 'background: none' > "$desktop_root/desktop-home/.fluxbox/overlay"
sed -i '/^session.styleOverlay:/d' "$desktop_root/desktop-home/.fluxbox/init"
printf '\nsession.styleOverlay: %s\n' "$desktop_root/desktop-home/.fluxbox/overlay" >> "$desktop_root/desktop-home/.fluxbox/init"
desktop_supervisors=()
xvfb_pid=""
stop_pids_bounded() {
    local ticks="$1"
    shift
    local pids=("$@")
    local pid alive
    for pid in "${pids[@]}"; do
        test -n "$pid" && kill -TERM "$pid" 2>/dev/null || true
    done
    while test "$ticks" -gt 0; do
        alive=0
        for pid in "${pids[@]}"; do
            if test -n "$pid" && kill -0 "$pid" 2>/dev/null; then
                alive=1
                break
            fi
        done
        test "$alive" -eq 0 && break
        sleep 0.1
        ticks=$((ticks - 1))
    done
    for pid in "${pids[@]}"; do
        test -n "$pid" && kill -KILL "$pid" 2>/dev/null || true
    done
    for pid in "${pids[@]}"; do
        test -n "$pid" && wait "$pid" 2>/dev/null || true
    done
}
desktop_cleanup() {
    trap - EXIT INT TERM HUP
    stop_pids_bounded 20 "${desktop_supervisors[@]}"
    if test -n "$xvfb_pid"; then
        stop_pids_bounded 15 "$xvfb_pid"
    fi
}
supervise_helper() {
    local helper_name="$1"
    local helper_log="$2"
    shift 2
    local helper_pid=""
    local restarts=0
    local delay=1
    stop_helper() {
        trap - INT TERM HUP
        if test -n "$helper_pid"; then
            stop_pids_bounded 15 "$helper_pid"
            helper_pid=""
        fi
        exit 0
    }
    trap stop_helper INT TERM HUP
    while true; do
        if test -f "$helper_log" && test "$(wc -c < "$helper_log" 2>/dev/null || echo 0)" -gt 2097152; then
            : > "$helper_log"
        fi
        "$@" >> "$helper_log" 2>&1 &
        helper_pid="$!"
        wait "$helper_pid" || true
        helper_pid=""
        if ! kill -0 "$xvfb_pid" 2>/dev/null; then
            exit 0
        fi
        restarts=$((restarts + 1))
        delay=$((restarts > 5 ? 5 : 1))
        printf '%s desktop: %s exited; restarting in %ss\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$helper_name" "$delay" >> "$helper_log" 2>&1 || true
        sleep "$delay" &
        helper_pid="$!"
        wait "$helper_pid" || true
        helper_pid=""
    done
}
if xdpyinfo -display "$DISPLAY" >/dev/null 2>&1; then echo 'desktop: display :20 is already in use' >&2; exit 1; fi
trap desktop_cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
Xvfb "$DISPLAY" -screen 0 "${desktop_geometry}x24" -nolisten tcp -extension MIT-SHM -auth "$XAUTHORITY" > "$desktop_root/logs/xvfb.log" 2>&1 &
xvfb_pid="$!"
for desktop_attempt in {1..79}; do
    if xdpyinfo -display "$DISPLAY" >/dev/null 2>&1; then break; fi
    kill -0 "$xvfb_pid"
    if (( desktop_attempt <= 4 )); then sleep 0.05; else sleep 0.2; fi
    if (( desktop_attempt == 79 )); then xdpyinfo -display "$DISPLAY" >/dev/null; fi
done
if [[ ${WHALETALK_DISPLAY_TOKEN:-} =~ ^[0-9a-f]{32}$ ]]; then
    printf '%s' "$WHALETALK_DISPLAY_TOKEN" > "$desktop_root/display-ready"
fi
: > "$desktop_root/logs/fluxbox.log"
supervise_helper fluxbox "$desktop_root/logs/fluxbox.log" env HOME="$desktop_root/desktop-home" fluxbox -rc "$desktop_root/desktop-home/.fluxbox/init" &
desktop_supervisors+=("$!")
: > "$desktop_root/logs/vnc.log"
supervise_helper x11vnc "$desktop_root/logs/vnc.log" x11vnc -display "$DISPLAY" -listen 127.0.0.1 -localhost -noipv6 -noshm -rfbport 5920 -rfbauth "$desktop_root/vnc.passwd" -forever -shared -wait 200 -defer 40 -nap &
desktop_supervisors+=("$!")
if test "${BIGFISH_NATIVE_VIEW:-0}" != 1; then
    : > "$desktop_root/logs/novnc.log"
    supervise_helper websockify "$desktop_root/logs/novnc.log" websockify --web=/usr/share/novnc 127.0.0.1:6081 127.0.0.1:5920 &
    desktop_supervisors+=("$!")
    echo 'desktop: local desktop is starting at http://127.0.0.1:6081/vnc.html'
else
    echo "desktop: native login display ${desktop_geometry}; browser relay disabled"
fi
wait "$xvfb_pid" || true
echo 'desktop: Xvfb exited; inspect extension logs' >&2
exit 1
