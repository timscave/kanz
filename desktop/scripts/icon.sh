#!/usr/bin/env bash
# Draws the app's icon in every size from docs/design/logo.svg, on a white tile so that the mark can
# be seen on a dark panel. The PNGs are committed. Needs rsvg-convert (librsvg).
set -euo pipefail

cd "$(dirname "$0")/.."
mkdir -p build/icons

icon="<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 64 64'>
<rect width='64' height='64' rx='14' fill='#fff'/>
<svg x='8' y='8' width='48' height='48'>$(cat ../docs/design/logo.svg)</svg></svg>"

for size in 16 32 48 64 128 256 512; do
  rsvg-convert --width "$size" --height "$size" --output "build/icons/${size}x${size}.png" <<<"$icon"
done
