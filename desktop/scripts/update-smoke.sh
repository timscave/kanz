#!/usr/bin/env bash
# Updates the packages of desktop/out on a clean Ubuntu 24.04 container, on a virtual display and with no
# network: the AppImage and the .deb update themselves to the same build with the version 99.0.0, which
# the stand-in for GitHub of the tests serves. A person's clicks do it (update-smoke.mjs).
#
#   desktop/scripts/update-smoke.sh
#
# Needs docker, the packages, desktop/node_modules, ui/dist, this machine's Node, and /dev/fuse: the
# AppImage is mounted as on a person's computer, which takes the capability SYS_ADMIN in the container.
set -euo pipefail

case "${1:-}" in
  '')
    desktop="$(cd "$(dirname "$0")/.." && pwd)"
    image="public.ecr.aws/docker/library/ubuntu:24.04"
    [ -e /dev/fuse ] || { echo "there is no /dev/fuse to mount the AppImage with" >&2; exit 1; }
    # A shared runner is sometimes refused for a while.
    for wait in 15 45 90 -; do
      docker pull -q "$image" >/dev/null && break
      [ "$wait" = - ] && { echo "could not pull $image" >&2; exit 1; }
      sleep "$wait"
    done
    KANZ_PACKAGE_BIN="$desktop/out/linux-unpacked/resources/bin/kanz" KANZ_PACKAGE_UI="$desktop/../ui/dist" \
      KANZ_PACKAGE_VERSION=99.0.0 npm run package --prefix "$desktop"
    name="kanz-update-smoke-$$"
    trap 'docker rm -f "$name" >/dev/null 2>&1' EXIT
    docker run --detach --init --shm-size=1g --name "$name" -v "$desktop:/desktop:ro" \
      --device /dev/fuse --cap-add SYS_ADMIN --security-opt apparmor=unconfined \
      -v "$(node -p 'process.execPath'):/usr/local/bin/node:ro" "$image" sleep infinity >/dev/null
    # Installing needs the network. The updates come from this computer.
    docker exec "$name" /desktop/scripts/update-smoke.sh --install
    docker network disconnect bridge "$name"
    docker exec "$name" /desktop/scripts/update-smoke.sh --try
    ;;
  --install)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    # The display, libatomic1 for Node, fusermount3 for the AppImage, and sudo for the stand-in below.
    apt-get install -y -qq --no-install-recommends xvfb xauth libatomic1 fuse3 sudo \
      /desktop/out/*.deb >/dev/null
    useradd --create-home tester
    # A container has nobody to ask for a password. This is where the app looks for pkexec, and it
    # answers as the test tells it.
    cat >/usr/bin/pkexec <<'PKEXEC'
#!/bin/sh
echo "$*" >>"$HOME/pkexec.log"
[ "$(cat "$HOME/pkexec-mode")" = grant ] || exit 126
[ "$1" = --disable-internal-agent ] && shift
exec sudo -n "$@"
PKEXEC
    chmod 755 /usr/bin/pkexec
    echo 'tester ALL=(root) NOPASSWD: /usr/bin/apt-get' >/etc/sudoers.d/tester
    chmod 440 /etc/sudoers.d/tester
    ;;
  --try)
    [ "$(ls /sys/class/net)" = lo ] || { echo "there is a network" >&2; exit 1; }
    cd /desktop
    # KANZ_APP: a package is tried, so app.mjs has no Electron of node_modules to look for. On a machine
    # that only packages, it was never downloaded.
    as_tester() {
      su tester -c "KANZ_APP=/opt/Kanz/kanz-desktop timeout 600 xvfb-run -a node scripts/update-smoke.mjs $1"
    }
    as_tester appimage
    # A computer without FUSE, where an AppImage has to be started unpacked.
    for program in fusermount3 fusermount; do
      while path="$(command -v "$program")" && [ -n "$path" ]; do
        rm -f "$(readlink -f "$path")" "$path"
      done
    done
    as_tester unpacked
    as_tester deb
    echo "update smoke: passed"
    ;;
  *)
    echo "usage: desktop/scripts/update-smoke.sh" >&2
    exit 2
    ;;
esac
