#!/usr/bin/env bash
# Runs `kanz service` on a computer that nobody signs in to: a container with a systemd of its own,
# which is then started again. Nothing of this computer's systemd is asked or changed.
#
#   scripts/service-smoke.sh [path of a kanz binary]
#
# Needs docker 28 or later. $IMAGE is the system, Ubuntu 24.04 without it. The binary needs a glibc as
# old as the one there, so one that was built on a newer system needs a newer IMAGE.
set -euo pipefail

cd "$(dirname "$0")/.."
binary="$(realpath "${1:-target/release/kanz}")"
image="${IMAGE:-public.ecr.aws/docker/library/ubuntu:24.04}"
name="kanz-service-smoke-$$"
trap 'docker rm -f "$name" >/dev/null 2>&1; docker rmi "$name" >/dev/null 2>&1' EXIT

docker build --quiet --tag "$name" - >/dev/null <<DOCKER
FROM $image
RUN if command -v apt-get; then apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install \
  -y -qq --no-install-recommends systemd systemd-sysv dbus-user-session libpam-systemd; fi
RUN useradd --create-home tester
RUN printf '#!/bin/sh\\necho "\$DISPLAY \$1" >/tmp/opened\\n' >/usr/bin/xdg-open && chmod +x /usr/bin/xdg-open
STOPSIGNAL SIGRTMIN+3
ENTRYPOINT ["/lib/systemd/systemd"]
DOCKER
# No privileges beyond its own cgroups: a privileged one could change the kernel of this computer.
docker run --detach --name "$name" --network none --cap-add SYS_ADMIN \
  --security-opt writable-cgroups=true --security-opt seccomp=unconfined \
  --security-opt apparmor=unconfined --tmpfs /run --tmpfs /tmp \
  --volume "$binary:/usr/bin/kanz:ro" "$name" >/dev/null

until_true() {
  for _ in $(seq 100); do
    "$@" >/dev/null 2>&1 && return
    sleep 0.2
  done
  echo "never came: $*" >&2
  docker exec "$name" journalctl --no-pager --lines 40 >&2 || true
  return 1
}
uid=$(docker run --rm --entrypoint id "$name" -u tester)
# As the user, without a session: only the manager that lingers is there.
as_user() {
  docker exec --user tester --env HOME=/home/tester --env "XDG_RUNTIME_DIR=/run/user/$uid" "$name" "$@"
}
running() { as_user kanz service status --json | grep -q '"running": true'; }
process() { as_user systemctl --user show kanz.service --property MainPID,ActiveEnterTimestampMonotonic; }
# Says what was found when it is not what it has to be.
is() {
  [ "$2" = "$3" ] && return
  printf '%s: found this\n%s\nand not this\n%s\n' "$1" "$2" "$3" >&2
  return 1
}

until_true docker exec "$name" loginctl enable-linger tester
until_true as_user systemctl --user show-environment
as_user kanz seed >/dev/null
as_user kanz service install
as_user kanz service status | grep -q 'with the computer, also when nobody signs in'
[ -z "$(docker exec "$name" loginctl list-sessions --no-legend | grep -v manager || true)" ]
before="$(as_user kanz log --json)"
first="$(process)"

echo "== the computer starts again"
docker restart "$name" >/dev/null
until_true running
[ "$(process)" != "$first" ]
as_user kanz service status
[ "$(as_user kanz log --json)" = "$before" ]

echo "== the folder of the backups, with nobody signed in and after a sign-in"
backups=/home/tester/.local/share/kanz/backups
if said="$(as_user kanz backups open 2>&1)"; then exit 1; fi
grep -q "It is $backups" <<<"$said"
# As a desktop does when it starts.
as_user systemctl --user set-environment DISPLAY=:7
as_user kanz backups open
[ "$(as_user cat /tmp/opened)" = ":7 $backups" ]

echo "== the file of the service is deleted by hand"
as_user rm /home/tester/.config/systemd/user/kanz.service
as_user systemctl --user daemon-reload
running
as_user kanz service remove
echo "systemd says right after it: $(process | paste -sd' ')"
is "what is left of the service" "$(as_user find /home/tester/.config/systemd -name 'kanz*' -ls)" ""
no_process() { process | grep -x 'MainPID=0'; }
until_true no_process
is "the log" "$(as_user kanz log --json)" "$before"
is "the settings" "$(as_user find /home/tester/.local/share/kanz -name kanz.toml)" \
  /home/tester/.local/share/kanz/kanz.toml
echo "service: started, answered, came back with the computer, and left the budget where it was"
