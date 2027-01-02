#!/usr/bin/env bash
# Builds everything and runs every suite once. Suites that don't depend on each other run at the same time.
#
#   scripts/check.sh                      everything
#   scripts/check.sh smoke chat           only these suites, after the build
#   scripts/check.sh --no-build chat      without building first
#   scripts/check.sh --shots <folder>     also save the pictures, one folder for each suite
#   scripts/check.sh --jobs 2             how many suites at the same time
#
# It prints one line for each suite. The whole output of a suite is in the folder it names at the end.
# On Linux, each app suite gets a virtual screen of its own (Xvfb), so nobody sees a window.
set -euo pipefail
cd "$(dirname "$0")/.."

# The slowest ones first, so that nothing long is left for the end.
# The parts of the phone suite have nothing in common, so each one is a suite here.
app_suites="phone-page phone-more answer-attacks name-attacks smoke beside browser browser-attacks agent servers links helpers helper-attacks setups shared-settings removing commands command-attacks schedules events limits snooze usage problems server-variables backup first-run install phone-server variables sign-in apps tools market issues phone-chat find everything message-box back several pages page-attacks chat settings"
# The package for Linux can only be made there.
[ "$(uname)" != Linux ] || app_suites="$app_suites installed installed-attacks"
all="server $app_suites lint unit types format"

cpus=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)

# Puts a screen in DISPLAY. Xvfb picks a free number itself, so that suites can start together.
screen_pid=
start_screen() {
  [ "$(uname)" = Linux ] || return 0
  if ! command -v Xvfb >/dev/null; then
    [ -n "${DISPLAY:-}" ] && return 0
    echo "There is no screen, and Xvfb is not installed" >&2
    return 1
  fi
  local number=$1/screen
  Xvfb -displayfd 3 -screen 0 1600x1000x24 -nolisten tcp 3>"$number" >"$1/xvfb.log" 2>&1 &
  screen_pid=$!
  until [ -s "$number" ]; do
    kill -0 "$screen_pid" 2>/dev/null || { cat "$1/xvfb.log" >&2; return 1; }
    sleep 0.05
  done
  DISPLAY=:$(cat "$number")
  export DISPLAY
}

run_suite() {
  case $1 in
    format) cargo fmt --check ;;
    lint) cargo clippy --all-targets -- -D warnings ;;
    types) pnpm typecheck ;;
    unit) pnpm test ;;
    server) cargo test --release --no-fail-fast ;;
    *)
      local extra=()
      if [ -n "${CHECK_SHOTS:-}" ]; then extra=(--shots "$CHECK_SHOTS/$1"); fi
      local file=$1
      case $1 in phone-*) file=phone; extra+=(--only "${1#phone-}") ;; esac
      start_screen "$CHECK_LOGS/$1.files"
      (cd apps/desktop && node "test/$file.ts" ${extra[@]+"${extra[@]}"})
      ;;
  esac
}

# One suite, as its own process: this script calls itself.
if [ "${1:-}" = --one ]; then
  suite=$2
  log=$CHECK_LOGS/$suite.log
  mkdir -p "$CHECK_LOGS/$suite.files"
  trap '[ -z "$screen_pid" ] || kill "$screen_pid" 2>/dev/null || true' EXIT
  began=$(date +%s)
  # Not in an `if`, because that would switch off -e inside of the function.
  set +e
  (set -e; trap '[ -z "$screen_pid" ] || kill "$screen_pid" 2>/dev/null || true' EXIT; run_suite "$suite") >"$log" 2>&1
  code=$?
  set -e
  took=$(($(date +%s) - began))
  case $suite in
    server) count=$(awk '/^test result/ {p += $4; f += $6} END {print p " passed, " f " failed"}' "$log") ;;
    unit) count=$(sed 's/\x1b\[[0-9;]*m//g' "$log" | awk '/ Tests / {for (i = 2; i <= NF; i++) {if ($i ~ /^passed/) p += $(i - 1); if ($i ~ /^failed/) f += $(i - 1)}} END {print p + 0 " passed, " f + 0 " failed"}') ;;
    format | lint | types) count= ;;
    *) count=$(awk '/^ok / {p++} /^FAIL / {f++} END {print p + 0 " passed, " f + 0 " failed"}' "$log") ;;
  esac
  if [ "$code" = 0 ]; then word="ok  "; else word=FAIL; fi
  printf '%s %-12s %4ss  %s\n' "$word" "$suite" "$took" "$count"
  if [ "$code" != 0 ]; then
    echo "$suite" >>"$CHECK_LOGS/failed"
    # The server of GitHub keeps no files, so what failed must be in these lines.
    # The reason of a Rust test is on the line after "panicked at".
    sed 's/\x1b\[[0-9;]*m//g' "$log" | sed '/panicked at/{N;s/\n/ /;}' | cut -c1-600 | grep -E '^FAIL |^test .* FAILED$|panicked at|^error|^ FAIL |^[A-Za-z]*Error: |^ +. [^ ]+\.test\.ts:[0-9]+' | head -20 | sed 's/^/       /' || true
  fi
  exit 0
fi

build=yes
jobs=$((cpus / 2))
[ "$jobs" -ge 1 ] || jobs=1
suites=
while [ $# -gt 0 ]; do
  case $1 in
    --no-build) build= ;;
    --jobs) jobs=$2; shift ;;
    --shots) mkdir -p "$2"; CHECK_SHOTS=$(cd "$2" && pwd); export CHECK_SHOTS; shift ;;
    -*) echo "Unknown option $1" >&2; exit 2 ;;
    *) case " $all " in *" $1 "*) suites="$suites $1" ;; *) echo "Unknown suite $1. There are: $all" >&2; exit 2 ;; esac ;;
  esac
  shift
done
[ -n "$suites" ] || suites=$all

CHECK_LOGS=$(mktemp -d "${TMPDIR:-/tmp}/ade-check-XXXXXX")
export CHECK_LOGS

if [ -n "$build" ]; then
  began=$(date +%s)
  # The app and the server have nothing in common, so they are built at the same time.
  (pnpm build) >"$CHECK_LOGS/build-app.log" 2>&1 &
  app=$!
  (cargo build --release --bin ade-daemon --examples && cargo test --release --no-run) >"$CHECK_LOGS/build-server.log" 2>&1 &
  server=$!
  failed=
  wait "$app" || failed="$failed app"
  wait "$server" || failed="$failed server"
  if [ -n "$failed" ]; then
    for part in $failed; do tail -40 "$CHECK_LOGS/build-$part.log"; done
    echo "FAIL build$failed"
    exit 1
  fi
  printf 'ok   %-12s %4ss\n' build "$(($(date +%s) - began))"
fi

# shellcheck disable=SC2086 # The names have no spaces, and each one is an argument.
printf '%s\n' $suites | xargs -P "$jobs" -n 1 "$0" --one

echo "Output: $CHECK_LOGS"
if [ -e "$CHECK_LOGS/failed" ]; then
  echo "$(wc -l <"$CHECK_LOGS/failed" | tr -d ' ') failed: $(tr '\n' ' ' <"$CHECK_LOGS/failed")"
  exit 1
fi
echo "Everything passed"
