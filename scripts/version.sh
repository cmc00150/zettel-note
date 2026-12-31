#!/usr/bin/env bash
# Cambia la versión en todos los sitios donde se escribe. Al llegar a `main`, GitHub publica esa versión.
#   scripts/version.sh          dice la actual
#   scripts/version.sh 0.2.0    la cambia
set -euo pipefail
cd "$(dirname "$0")/.."

now=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
[ $# -eq 0 ] && { echo "$now"; exit; }
[[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "La versión tiene que ser como 0.2.0" >&2; exit 1; }

sed -i "s/^version = \"$now\"$/version = \"$1\"/" Cargo.toml apps/mobile/Cargo.toml
sed -i "s/\"version\": \"$now\"/\"version\": \"$1\"/" apps/web/package.json apps/mobile/tauri.conf.json
# En los Cargo.lock solo cambian los paquetes del proyecto.
sed -i "/^name = \"zettel-/{n;s/^version = .*/version = \"$1\"/}" Cargo.lock apps/mobile/Cargo.lock
echo "$now → $1"
