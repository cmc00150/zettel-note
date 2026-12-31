#!/usr/bin/env bash
# Compila la APK de Zettel Note dentro de Docker. En tu sistema no se instala nada.
#   ./apk.sh          deja zettel-note.apk en la raíz del proyecto
#   ./apk.sh publicar deja zettel-note-sin-firmar.apk, la que firma y publica GitHub
#   ./apk.sh limpiar  borra la imagen y la caché
# Al construir la imagen se aceptan las licencias del SDK de Android.
set -euo pipefail

IMAGE=zettel-android CACHE=zettel-android-cache
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
docker() { if command docker info >/dev/null 2>&1; then command docker "$@"; else sudo docker "$@"; fi; }

if [ "${1:-}" = limpiar ]; then
  docker volume rm -f "$CACHE"
  docker image rm -f "$IMAGE"
  rm -rf "$ROOT/apps/mobile/gen"
  exit
fi

bash "$ROOT/apps/web/vendor/tesseract.sh" # para leer fotos sin conexión

docker build -t "$IMAGE" - <<'DOCKERFILE'
FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends openjdk-21-jdk-headless unzip pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
ENV JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64 ANDROID_HOME=/opt/android NDK_HOME=/opt/android/ndk/29.0.14206865
RUN curl -fsSL -o /tmp/t.zip https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip \
 && mkdir -p $ANDROID_HOME/cmdline-tools && unzip -q /tmp/t.zip -d $ANDROID_HOME/cmdline-tools \
 && mv $ANDROID_HOME/cmdline-tools/cmdline-tools $ANDROID_HOME/cmdline-tools/latest && rm /tmp/t.zip
RUN S=$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager; (yes || true) | $S --licenses >/dev/null \
 && $S "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;29.0.14206865" >/dev/null \
 && test -f $NDK_HOME/source.properties
RUN rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android \
 && cargo install tauri-cli --version '^2' --locked && rm -rf /usr/local/cargo/registry
# El contenedor corre con tu usuario, para que nada en el proyecto quede como root.
RUN mkdir /cache && chmod 777 /cache && chmod -R a+rwX $ANDROID_HOME /usr/local/rustup
ENV HOME=/cache CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target GRADLE_USER_HOME=/cache/gradle JAVA_TOOL_OPTIONS=-Duser.home=/cache
DOCKERFILE

TIPO=debug SALIDA=zettel-note.apk
[ "${1:-}" = publicar ] && TIPO=release SALIDA=zettel-note-sin-firmar.apk

docker run --rm --init -e TIPO=$TIPO -e SALIDA=$SALIDA --user "$(id -u):$(id -g)" -v "$ROOT:/app" -v "$CACHE:/cache" -w /app/apps/mobile "$IMAGE" bash -euc '
  [ -d gen/android ] || cargo tauri android init --ci
  # Para leer el DNS de la red en la que está el móvil.
  M=gen/android/app/src/main/AndroidManifest.xml
  grep -q ACCESS_NETWORK_STATE $M || sed -i "/android.permission.INTERNET/a\    <uses-permission android:name=\"android.permission.ACCESS_NETWORK_STATE\" />" $M
  # La app admite servidores por http://, y avisa de que van sin cifrar.
  sed -i "s/\(usesCleartextTraffic\"\] = \)\"false\"/\1\"true\"/" gen/android/app/build.gradle.kts
  rm -rf gen/android/app/build/outputs/apk
  cargo tauri android build $([ $TIPO = debug ] && echo --debug) --apk --target aarch64 --ci
  cp "$(find gen/android/app/build/outputs/apk -name "*$TIPO*.apk" | head -1)" /app/$SALIDA'

echo "Lista: $ROOT/$SALIDA"
