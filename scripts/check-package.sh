#!/usr/bin/env bash
# Installs the package of the app on an Ubuntu in a container, uses it, puts a second version over it, and removes it.
# It needs Docker, and runs on GitHub for each push.
# The program is built here, so this computer has to be an Ubuntu 24.04, too. The container gets rights that could reach
# the computer around it. So this is for a computer that nobody needs afterwards, such as one of GitHub.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v docker >/dev/null || { echo "This needs Docker" >&2; exit 1; }
work=$(mktemp -d)
name=ade-package-$$
trap 'docker rm --force "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

# The first one as somebody would get it
scripts/package-linux.sh --version 0.1.0 --out "$work"
cargo build --release --bin ade-daemon --example fake_agent
scripts/package-linux.sh --version 0.2.0 --no-build --fast --out "$work"
chmod 755 "$work"

# Nothing of what ADE needs is named here, because its package has to ask for it.
# A desktop has a screen and a font, and the user may become root with a password.
docker build --quiet --tag ade-package-test - >/dev/null <<'END'
FROM ubuntu:24.04
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates fonts-liberation sudo xauth xvfb \
  && useradd --create-home --shell /bin/bash mira && echo 'mira ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/mira
END
node=$(dirname "$(dirname "$(readlink -f "$(command -v node)")")")
# The container sees only what the test needs, and not .git.
source=()
for part in package.json apps packages node_modules target/release/examples/fake_agent; do
  source+=(--volume "$PWD/$part:/source/$part:ro")
done
# Chromium makes its sandbox itself, which a container doesn't allow without these.
docker run --detach --name "$name" --hostname homelab --shm-size 1g --init \
  --cap-add SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined --security-opt systempaths=unconfined \
  "${source[@]}" --volume "$work:/packages:ro" --volume "$node/bin/node:/node/bin/node:ro" ade-package-test sleep infinity >/dev/null
docker exec --user mira --workdir /source/apps/desktop --env PATH=/node/bin:/usr/bin:/bin:/usr/sbin:/sbin --env ADE_IN_CONTAINER=1 "$name" \
  xvfb-run --auto-servernum --server-args '-screen 0 1600x1000x24 -nolisten tcp' node test/installed.ts --system /packages
