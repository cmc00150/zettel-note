S=./target/debug/zettel-server
$S demo --db /tmp/z.db; $S --db /tmp/z.db --models-url no & sleep 15
adb install z.apk; adb logcat -c; adb shell am start -W -n es.zettelnote.app/.MainActivity; sleep 20
adb exec-out screencap -p > prueba/1.png
P=$(adb shell pidof es.zettelnote.app | tr -d '\r'); echo "pid $P"
adb forward tcp:9222 localabstract:webview_devtools_remote_$P
CODE=$($S pair --db /tmp/z.db | grep -E '^[A-Z2-7]{80}$') node prueba/p.mjs; R=$?
adb exec-out screencap -p > prueba/2.png
$S devices --db /tmp/z.db
adb logcat -d | grep -i -E "rust|panic|iroh|zettel|chromium|AndroidRuntime" | tail -60
exit $R
