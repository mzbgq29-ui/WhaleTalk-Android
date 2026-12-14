#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Run only on a disposable GitHub Actions emulator, after the native fixtures.
set -euo pipefail
[[ "${GITHUB_ACTIONS:-}" == true && "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" == 1 ]]
package=dev.bigfish.nativebot.uicheck
runner="$package.test/androidx.test.runner.AndroidJUnitRunner"
mkdir -p reports
adb shell svc power stayon true
adb shell settings put system screen_off_timeout 1800000
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
pull_previews() {
    local target=$1 attempt archive="$RUNNER_TEMP/studio-$1.tar"
    # A short adb stream must not leave a half-extracted gallery in the report.
    # shell -T keeps binary output intact and propagates the remote exit status.
    for attempt in 1 2 3; do
        if adb shell -T run-as "$package" tar cf - -C files ui-preview > "$archive" &&
            tar tf "$archive" > /dev/null && tar xf "$archive" -C "reports/$target"; then
            return 0
        fi
        echo "::warning::Could not copy $target screenshots on attempt $attempt"
    done
    return 1
}
check_studio() {
    local name=$1 output="reports/studio-$1.txt" preview
    adb shell pm clear "$package" | grep -q Success
    adb logcat -c
    adb shell am instrument -w -r -e capture true -e class io.astrbot.android.StudioOnboardingTest "$runner" | tee "$output"
    mkdir -p "reports/$name"
    if ! grep -Eq '^OK \([1-9][0-9]* tests?\)' "$output" || grep -Eq 'FAILURES!!!|INSTRUMENTATION_FAILED|Process crashed|shortMsg=' "$output"; then
        adb logcat -d -b crash > "reports/crash-$name.txt"
        pull_previews "$name" || true
        grep -E 'Exception|AssertionError|[Ee]rror|OnboardingTest.kt' "$output" "reports/crash-$name.txt" | head -15 | cut -c1-360 | sed 's/^/::error title=Studio test::/' || true
        exit 1
    fi
    pull_previews "$name" || { echo "::error::Incomplete $name screenshot transfer"; exit 1; }
    for preview in 01-welcome 02-model 03-demo 04-qq 05-setup 06-home 07-settings 07a-advanced \
        08-background 09-appearance 10-large-settings 11-tools 12-model-form; do
        test -s "reports/$name/ui-preview/$preview.png" || { echo "::error::Missing $name/$preview.png"; exit 1; }
    done
}
adb shell wm size 1080x2280
adb shell wm density 420
adb shell settings put system font_scale 1.0
adb shell cmd uimode night no
check_studio light
adb shell wm size 720x1280
adb shell wm density 360
adb shell settings put system font_scale 1.4
adb shell cmd uimode night yes
check_studio compact-dark
adb shell pm clear "$package" | grep -q Success
adb shell am instrument -w -r -e class io.astrbot.android.StudioUpgradeTest "$runner" | tee reports/studio-upgrade.txt
grep -Eq '^OK \([1-9][0-9]* tests?\)' reports/studio-upgrade.txt
! grep -Eq 'FAILURES!!!|INSTRUMENTATION_FAILED|Process crashed|shortMsg=' reports/studio-upgrade.txt
