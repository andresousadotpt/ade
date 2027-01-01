#!/bin/sh
# Installs, updates and removes the server of ADE. docs/install.md is the contract.
#
#   sh install.sh look [<text>]            prints what is there, and changes nothing. The server signs the text
#   sh install.sh install <sha256>         puts ~/.local/share/ade/new in place, without starting it
#   sh install.sh start                    starts it, and waits until it answers
#   sh install.sh stop
#   sh install.sh remove [--keep-data]     deletes it again
#
# Everything is in your home folder, and nothing runs as root.
set -eu
umask 077
export LC_ALL=C

HOME_FOLDER=$HOME/.local/share/ade
PROGRAM=$HOME_FOLDER/bin/ade-daemon
DATA=$HOME_FOLDER/data
PORT=${ADE_MACHINE_PORT:-41830}
UNIT=$HOME/.config/systemd/user/ade.service
LABEL=dev.ade.server
PLIST=$HOME/Library/LaunchAgents/$LABEL.plist
# There when this script let the service go on without a sign-in.
LINGER=$HOME_FOLDER/linger

say() { printf '%s\n' "$*"; }
fail() {
  printf '%s\n' "$*" >&2
  exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }
is_root() { [ "$(id -u)" -eq 0 ]; }

case $(uname -s) in
  Linux) OS=linux ;;
  Darwin) OS=macos ;;
  *) OS=other ;;
esac
case $(uname -m) in
  x86_64 | amd64) CHIP=x64 ;;
  aarch64 | arm64) CHIP=arm64 ;;
  *) CHIP=$(uname -m) ;;
esac

# --- The service ---

# A sign-in over ssh doesn't always say where the user's own systemd is.
user_systemd() {
  XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)} systemctl --user "$@"
}

# The one of the user without a desktop, when nobody is signed in on the screen.
mac_domain() {
  if launchctl print "gui/$(id -u)" >/dev/null 2>&1; then
    printf 'gui/%s' "$(id -u)"
  else
    printf 'user/%s' "$(id -u)"
  fi
}

# Asks the system, and not for the file of the service: one can be there without the other.
# An error when it still runs.
stop_service() {
  if [ $OS != macos ]; then
    state=$(user_systemd show ade.service --property=ActiveState --value 2>/dev/null) || {
      # Without systemd of this user, nothing runs.
      [ ! -f "$UNIT" ]
      return
    }
    [ "$state" = inactive ] || user_systemd stop ade.service
    return
  fi
  # It can be from a time when somebody, or nobody, was signed in on the screen.
  for domain in "gui/$(id -u)" "user/$(id -u)"; do
    launchctl print "$domain/$LABEL" >/dev/null 2>&1 || continue
    launchctl bootout "$domain/$LABEL" >/dev/null 2>&1 || true
    # That doesn't wait for the end of it.
    tries=0
    while launchctl print "$domain/$LABEL" >/dev/null 2>&1; do
      tries=$((tries + 1))
      [ $tries -lt 150 ] || return 1
      sleep 0.2
    done
  done
}

# A server that somebody started by hand isn't a service.
has_ended() { [ ! -x "$PROGRAM" ] || [ "$("$PROGRAM" ended --data "$DATA" 2>/dev/null || true)" != runs ]; }

start_service() {
  if [ $OS = macos ]; then
    stop_service
    launchctl bootstrap "$(mac_domain)" "$PLIST"
  else
    user_systemd enable ade.service
    user_systemd restart ade.service
  fi
}


# So that agents and Git are found, as in a terminal. What else the shell prints doesn't count.
shell_path() {
  found=$("${SHELL:-/bin/sh}" -lc 'printf "\nade-path:%s\n" "$PATH"' 2>/dev/null </dev/null | sed -n 's/^ade-path://p' | tail -n 1) || true
  printf '%s' "${found:-$PATH}"
}

write_unit() {
  # systemd reads % and \ and " in its own way.
  path=$(shell_path | sed 's/\\/\\\\/g; s/"/\\"/g; s/%/%%/g')
  mkdir -p "$(dirname "$UNIT")"
  cat >"$UNIT" <<END
[Unit]
Description=ADE server

[Service]
ExecStart=%h/.local/share/ade/bin/ade-daemon --service --port 0 --machine-port $PORT --data %h/.local/share/ade/data --worktrees %h/ade/worktrees
Environment="PATH=$path"
Restart=always
RestartSec=3
# An agent gets the time to end that the server gives it.
KillMode=mixed
TimeoutStopSec=15

[Install]
WantedBy=default.target
END
  user_systemd daemon-reload
}

for_xml() { sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g'; }

write_plist() {
  path=$(shell_path | for_xml)
  home=$(printf '%s' "$HOME" | for_xml)
  mkdir -p "$(dirname "$PLIST")"
  cat >"$PLIST" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>$home/.local/share/ade/bin/ade-daemon</string>
    <string>--service</string>
    <string>--port</string><string>0</string>
    <string>--machine-port</string><string>$PORT</string>
    <string>--data</string><string>$home/.local/share/ade/data</string>
    <string>--worktrees</string><string>$home/ade/worktrees</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict><key>PATH</key><string>$path</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>3</integer>
  <key>StandardOutPath</key><string>$home/.local/share/ade/server.log</string>
  <key>StandardErrorPath</key><string>$home/.local/share/ade/server.log</string>
</dict>
</plist>
END
}

# A service of a user ends when the user signs out, unless the system lets it go on.
let_it_go_on() {
  name=$(id -un)
  [ "$(loginctl show-user "$name" --property=Linger --value 2>/dev/null || true)" = yes ] && return 0
  if ! loginctl enable-linger 2>/dev/null; then
    fail "This computer stops the server when you sign out, and only an administrator can change that here. Run this there once, and try again: sudo loginctl enable-linger $name"
  fi
  : >"$LINGER"
  # The user's own systemd starts now.
  tries=0
  until user_systemd show-environment >/dev/null 2>&1; do
    tries=$((tries + 1))
    [ $tries -lt 50 ] || fail "systemd of this user doesn't answer"
    sleep 0.2
  done
}

# --- The commands ---

system_name() {
  if [ $OS = macos ]; then
    say "macOS $(sw_vers -productVersion)"
  elif [ -r /etc/os-release ]; then
    (. /etc/os-release && say "${NAME:-Linux} ${VERSION_ID:-}")
  else
    uname -s
  fi
}

look() {
  say "ade-look=1"
  say "os=$OS"
  say "chip=$CHIP"
  say "system=$(system_name)"
  # In units of 1,024 bytes. The folder may not be there yet.
  say "free=$(df -Pk "$HOME" | awk 'NR == 2 { print $4 }')"
  # On a Mac without the tools of Xcode, /usr/bin/git only opens a dialog.
  if [ $OS != macos ] || xcode-select -p >/dev/null 2>&1; then
    has git && say "git=$(git --version | sed 's/^git version \([^ ]*\).*/\1/')"
  fi
  if [ -x "$PROGRAM" ]; then
    say "version=$("$PROGRAM" --version | sed 's/^[^ ]* //')"
    say "proof=$("$PROGRAM" prove --data "$DATA" --question "${1:-}" || true)"
  fi
  if is_root; then say "problem=root"; fi
  if [ $OS = linux ]; then
    # In a container without it, this says "offline".
    case $(systemctl is-system-running 2>/dev/null || true) in
      '' | offline) say "problem=systemd" ;;
    esac
  fi
  tailscale=$(command -v tailscale || true)
  [ -n "$tailscale" ] || tailscale=/Applications/Tailscale.app/Contents/MacOS/Tailscale
  if [ -x "$tailscale" ]; then
    say "tailnet=$("$tailscale" status --json --peers=false 2>/dev/null </dev/null | sed -n 's/^ *"DNSName": *"\([^"]*\)".*/\1/p' | head -n 1)"
  fi
}

sum_of() {
  if has sha256sum; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{ print $1 }'
}

install() {
  if is_root; then fail "ADE's server never runs as root. Make a user for it, and sign in as that one"; fi
  new=$HOME_FOLDER/new
  [ -f "$new" ] || fail "There is no program at $new"
  [ "$(sum_of "$new")" = "$1" ] || fail "The program didn't arrive in one piece"
  chmod 700 "$new"
  version=$("$new" --version 2>&1) || fail "The program doesn't run on this computer: $version"
  if [ $OS = linux ]; then let_it_go_on; fi
  mkdir -p "$HOME_FOLDER/bin" "$DATA"
  chmod 700 "$HOME_FOLDER" "$DATA"
  { stop_service && has_ended; } || fail "The server that is there doesn't stop, so it stays as it is"
  # Only one that worked is worth going back to.
  if [ -f "$PROGRAM" ] && [ ! -f "$PROGRAM.old" ]; then mv "$PROGRAM" "$PROGRAM.old"; fi
  mv "$new" "$PROGRAM"
  if [ $OS = macos ]; then write_plist; else write_unit; fi
  say "$version is in place"
}

# ADE_START_SECONDS is only for tests.
answers() { "$PROGRAM" door --data "$DATA" --machine-port "$PORT" --seconds "${ADE_START_SECONDS:-20}"; }

start() {
  [ -f "$UNIT" ] || [ -f "$PLIST" ] || fail "ADE is not installed here"
  start_service
  if answers; then
    rm -f "$PROGRAM.old"
    say "The server runs"
    return
  fi
  if [ -f "$PROGRAM.old" ]; then
    stop_service || true
    mv "$PROGRAM.old" "$PROGRAM"
    start_service
    answers || fail "The new server doesn't answer, and the one before it doesn't, either"
    fail "The new server doesn't answer. The one before it runs again"
  fi
  fail "The server doesn't answer"
}

remove() {
  keep=${1:-}
  if [ "$keep" != --keep-data ]; then
    # Behind it can be things of somebody else.
    for folder in "$HOME_FOLDER" "$DATA"; do
      [ ! -L "$folder" ] || fail "$folder is a link, and ADE deletes nothing behind one. Delete ADE's files there and the link yourself, and then use Remove"
    done
  fi
  { stop_service && has_ended; } || fail "The server doesn't stop, so nothing was deleted"
  # The key and the program go last, so that this can run again when something can't be deleted.
  if [ "$keep" != --keep-data ] && [ -d "$DATA" ]; then
    find "${DATA:?}" -mindepth 1 -maxdepth 1 ! -name machine.key -exec rm -rf {} + || fail "Not all of the data could be deleted. What is left is in $DATA"
  fi
  if [ $OS = macos ]; then
    rm -f "$PLIST"
  elif [ -f "$UNIT" ]; then
    user_systemd disable ade.service || true
    rm -f "$UNIT"
    user_systemd daemon-reload || true
  fi
  if [ -f "$LINGER" ]; then loginctl disable-linger || true; fi
  if [ "$keep" = --keep-data ]; then
    rm -f "$PROGRAM" "$PROGRAM.old" "${HOME_FOLDER:?}/new" "${HOME_FOLDER:?}/install.sh" "${HOME_FOLDER:?}/server.log" "$LINGER"
    rmdir "${HOME_FOLDER:?}/bin" 2>/dev/null || true
    say "ADE is removed. Its data is still in $DATA"
  else
    rm -rf "${HOME_FOLDER:?}"
    say "ADE and its data are removed"
  fi
}

# The whole script is read before anything runs, also when it comes through ssh.
main() {
  command=${1:-}
  [ $# -eq 0 ] || shift
  case $command in
    look) look "$@" ;;
    install | start | stop | remove)
      [ $OS != other ] || fail "ADE runs on Linux and macOS"
      case $command in
        install) install "${1:?the SHA-256 is missing}" ;;
        start) start ;;
        stop) stop_service ;;
        remove) remove "$@" ;;
      esac
      ;;
    *) fail "Use look, install, start, stop or remove" ;;
  esac
}

main "$@"
