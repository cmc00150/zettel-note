#!/usr/bin/env bash
# Descarga el lector de texto (Tesseract.js, Apache-2.0) para que las fotos se lean
# sin conexión. Sin esto, la app lo descarga la primera vez que lo usa.
set -euo pipefail
cd "$(dirname "$0")"; mkdir -p tesseract; cd tesseract
CDN=https://cdn.jsdelivr.net/npm V=7.0.0
for f in "tesseract.js@$V/dist/tesseract.min.js" "tesseract.js@$V/dist/worker.min.js" \
  "tesseract.js-core@$V/tesseract-core-lstm.wasm.js" "tesseract.js-core@$V/tesseract-core-simd-lstm.wasm.js" "tesseract.js-core@$V/tesseract-core-relaxedsimd-lstm.wasm.js"; do
  [ -s "$(basename "$f")" ] || { curl -fsSL -o t.tmp "$CDN/$f"; mv t.tmp "$(basename "$f")"; }
done
