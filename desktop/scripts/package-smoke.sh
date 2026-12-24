#!/usr/bin/env bash
# Opens the packages of desktop/out on a clean Ubuntu 24.04 container, on a virtual display and with
# no network: the .deb with only what it declares, and the AppImage. Each has a month of budgeting, and
# the .deb is held to the time budgets.
#
#   desktop/scripts/package-smoke.sh
#
# Needs docker, the packages, desktop/node_modules and this machine's Node, which drives the app.
set -euo pipefail

case "${1:-}" in
  '')
    desktop="$(cd "$(dirname "$0")/.." && pwd)"
    image="public.ecr.aws/docker/library/ubuntu:24.04"
    # A shared runner is sometimes refused for a while.
    for wait in 15 45 90 -; do
      docker pull -q "$image" >/dev/null && break
      [ "$wait" = - ] && { echo "could not pull $image" >&2; exit 1; }
      sleep "$wait"
    done
    name="kanz-package-smoke-$$"
    trap 'docker rm -f "$name" >/dev/null 2>&1' EXIT
    docker run --detach --init --shm-size=1g --name "$name" -v "$desktop:/desktop:ro" \
      -v "$(node -p 'process.execPath'):/usr/local/bin/node:ro" "$image" sleep infinity >/dev/null
    inside() { docker exec --env KANZ_REQUIRE_TIME_BUDGETS "$name" /desktop/scripts/package-smoke.sh "$@"; }
    # Installing needs the network. The apps then open without one.
    inside --install
    docker network disconnect bridge "$name"
    inside --deb &
    deb=$!
    inside --appimage
    wait "$deb"
    inside --times
    ;;
  --install)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    # The display, and libatomic1 for Node. The app's libraries come from what the .deb declares.
    apt-get install -y -qq --no-install-recommends xvfb xauth libatomic1 /desktop/out/*.deb >/dev/null
    useradd --create-home tester
    ;;
  --deb | --appimage | --times)
    [ "$(ls /sys/class/net)" = lo ] || { echo "there is a network" >&2; exit 1; }
    app=/opt/Kanz/kanz-desktop
    display=98
    if [ "$1" = --appimage ]; then
      app="$(echo /desktop/out/*.AppImage)"
      display=99
      # A container has no FUSE to mount it with, so it unpacks itself.
      export APPIMAGE_EXTRACT_AND_RUN=1
    else
      [ "$(readlink -f /usr/bin/kanz)" = /opt/Kanz/resources/bin/kanz ]
    fi
    echo "== $app"
    # Chromium's sandbox needs user namespaces, which a container refuses.
    export KANZ_APP="$app" KANZ_APP_ARGS=--no-sandbox KANZ_SMOKE_DISPLAY=1
    # `kanz` on the PATH is the one of the .deb, which is the same.
    if [ "$1" = --times ]; then
      su tester -c "xvfb-run -n $display node /desktop/scripts/e2e.mjs times"
    else
      su tester -c "xvfb-run -n $display node /desktop/scripts/smoke.mjs"
      su tester -c "xvfb-run -n $display node /desktop/scripts/e2e.mjs month"
    fi
    ;;
  *)
    echo "usage: desktop/scripts/package-smoke.sh" >&2
    exit 2
    ;;
esac
