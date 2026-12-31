#!/usr/bin/env bash
# Comprueba en un emulador que la APK se instala, abre y pinta la interfaz. Lee la pantalla con
# Tesseract: `uiautomator` no sirve, porque espera a que nada se mueva.
set -uo pipefail
APP=es.zettelnote.app
look() { adb exec-out screencap -p > pantalla.png; tesseract pantalla.png - --psm 11 2>/dev/null | grep -v '^\s*$'; }
fail() {
  echo "::error::$1"
  echo "--- en pantalla"; look
  echo "--- registro"; adb logcat -d | grep -iE "$APP|chromium|webview|tauri|rust|AndroidRuntime|libc  " | tail -80
  exit 1
}

adb install "$1" || fail "La APK no se instala"
adb shell am start -W -n $APP/.MainActivity || fail "La APK no arranca"
for _ in $(seq 20); do
  sleep 3
  adb shell pidof $APP >/dev/null || fail "La app se ha cerrado sola"
  if look | grep -qi "fichero"; then echo "::notice::La app abre y enseña la interfaz"; look; exit; fi
done
fail "La app abre, pero no enseña la interfaz"
