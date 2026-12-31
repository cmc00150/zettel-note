#!/usr/bin/env bash
# Comprueba en un emulador que la APK se instala, abre y pinta la interfaz.
set -uo pipefail
APP=es.zettelnote.app
fail() { echo "::error::$1"; adb logcat -d -b crash | tail -40; adb exec-out screencap -p > pantalla.png; exit 1; }

adb install "$1" || fail "La APK no se instala"
adb shell am start -W -n $APP/.MainActivity || fail "La APK no arranca"
for _ in $(seq 20); do
  sleep 3
  adb shell pidof $APP >/dev/null || fail "La app se ha cerrado sola"
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1
  if adb shell cat /sdcard/ui.xml | grep -q "Fichero"; then
    adb exec-out screencap -p > pantalla.png
    echo "::notice::La app abre y enseña el fichero"; exit
  fi
done
fail "La app abre, pero no enseña la interfaz"
