#!/usr/bin/env bash
# Installs, updates and removes the server on an Ubuntu with its own SSH server and systemd, in a container.
# It needs Docker, and runs on GitHub for each push. Your own ssh settings, keys and known computers are not used.
# The program is built here, so this computer has to be an Ubuntu 24.04, too.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v docker >/dev/null || { echo "This needs Docker" >&2; exit 1; }
work=$(mktemp -d)
name=ade-install-$$
ssh_port=42022
door_port=42031
end() {
  code=$?
  if [ $code -ne 0 ]; then
    docker exec "$name" journalctl --no-pager --lines 80 2>/dev/null || true
  fi
  docker rm --force "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
  exit $code
}
trap end EXIT

cargo build --release --manifest-path crates/ade-daemon/Cargo.toml --bin ade-daemon --example fake_agent
docker build --quiet --tag ade-install-test crates/ade-daemon/tests/container
docker run --detach --name "$name" --hostname hetzner-1 --privileged --cgroupns private --tmpfs /run --tmpfs /run/lock \
  --publish "127.0.0.1:$ssh_port:22" --publish "127.0.0.1:$door_port:41831" ade-install-test >/dev/null

for key in right wrong; do ssh-keygen -q -t ed25519 -N "" -C made-up -f "$work/$key"; done
docker cp --quiet "$work/right.pub" "$name:/home/ade/.ssh/authorized_keys"
docker exec "$name" chown ade:ade /home/ade/.ssh/authorized_keys
docker cp --quiet target/release/examples/fake_agent "$name:/usr/local/bin/fake_agent"
# From the container itself, so that no key is accepted without looking.
docker exec "$name" cat /etc/ssh/ssh_host_ed25519_key.pub | sed "s/^/[127.0.0.1]:$ssh_port /" >"$work/known"

cat >"$work/config" <<END
Host stranger
  UserKnownHostsFile $work/nobody
Host wrong-key
  IdentityFile $work/wrong
Host hetzner-1 stranger
  IdentityFile $work/right
Host *
  HostName 127.0.0.1
  Port $ssh_port
  User ade
  IdentitiesOnly yes
  UserKnownHostsFile $work/known
  GlobalKnownHostsFile /dev/null
END
mkdir "$work/bin"
printf '#!/bin/sh\nexec %s -F "%s" "$@"\n' "$(command -v ssh)" "$work/config" >"$work/bin/ssh"
chmod 700 "$work/bin/ssh"

tries=0
until "$work/bin/ssh" -o BatchMode=yes hetzner-1 true 2>"$work/errors"; do
  tries=$((tries + 1))
  [ $tries -lt 120 ] || { cat "$work/errors" >&2; exit 1; }
  sleep 0.5
done

ADE_TEST_TOOLS=$work/bin ADE_TEST_PORT=$door_port ADE_TEST_CONTAINER=$name \
  cargo test --release --manifest-path crates/ade-daemon/Cargo.toml --test server -- --ignored --exact --nocapture \
  install::a_server_should_come_and_go_in_a_container
