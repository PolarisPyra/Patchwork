#!/usr/bin/env bash
# Runs a Patchwork binary cut off from the network, the desktop session and the user's own data,
# and makes sure it, and everything it starts, is gone when this script ends, however it ends.
#
# The app runs as PID 1 of its own PID namespace: when it or this script dies, the kernel kills
# every process inside, agent CLIs and helpers included. Links it tries to open are written to
# opened-urls.log instead of reaching a browser.
set -euo pipefail

usage="usage: _tools/isolated-run.sh [--data DIR] [--real-home] [--seconds N] [--label TEXT]
       [--sample] [--network] [--keep] [--] BINARY [ARGS...]"
help="Run BINARY isolated, then clean up.

  --data DIR   use DIR for the app's data (kept afterwards); default is a new temporary folder
  --real-home  keep your HOME, so agent CLIs see their sign-ins (XDG folders stay under DIR)
  --seconds N  stop the app after N seconds; default is to wait until it closes
  --label TEXT the label the app shows in its title bar; default \"Isolated\"
  --sample     print the app's anonymous memory (RssAnon, MB) every half second
  --network    keep the network (for agent runs that need their API)
  --keep       keep the temporary data folder"

data="" real_home=0 seconds=0 label="Isolated" sample=0 network=0 keep=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --data) data="$(realpath -m "$2")"; keep=1; shift 2 ;;
    --real-home) real_home=1; shift ;;
    --seconds) seconds="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --sample) sample=1; shift ;;
    --network) network=1; shift ;;
    --keep) keep=1; shift ;;
    --help|-h) echo "$usage"; echo; echo "$help"; exit 0 ;;
    --) shift; break ;;
    -*) echo "$usage" >&2; exit 2 ;;
    *) break ;;
  esac
done
if [ "$#" -lt 1 ]; then echo "$usage" >&2; exit 2; fi
binary="$(command -v "$1" || true)"
if [ -z "$binary" ]; then echo "isolated-run: no such program: $1" >&2; exit 2; fi
binary="$(realpath "$binary")"; shift

if [ -z "$data" ]; then data="$(mktemp -d "${TMPDIR:-/tmp}/patchwork-isolated.XXXXXX")"; fi
mkdir -p "$data"/{home,config,share,state,cache,bin}
mkdir -p -m 700 "$data/run"
: > "$data/opened-urls.log"

# Every way the app or an agent CLI opens a link ends here, logged, never in a browser.
for opener in xdg-open gio kde-open kde-open5 gnome-open x-www-browser www-browser sensible-browser; do
  printf '#!/bin/sh\nprintf "%%s %%s\\n" "$(basename "$0")" "$*" >> %q\nexit 1\n' \
    "$data/opened-urls.log" > "$data/bin/$opener"
  chmod +x "$data/bin/$opener"
done

runner="" app=""
cleanup() {
  local status=$?
  trap - EXIT INT TERM HUP
  if [ -n "$app" ] && kill -0 "$app" 2>/dev/null; then
    kill -TERM "$app" 2>/dev/null || true
    for _ in $(seq 20); do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
  fi
  # Killing the namespace's parent takes PID 1, and so everything inside, with it.
  if [ -n "$runner" ]; then kill -KILL "$runner" 2>/dev/null || true; wait "$runner" 2>/dev/null || true; fi
  if [ -s "$data/opened-urls.log" ]; then
    echo "isolated-run: $(wc -l < "$data/opened-urls.log") link(s) the app tried to open:" >&2
    cut -c1-160 "$data/opened-urls.log" >&2
  fi
  if [ "$keep" = 1 ]; then echo "isolated-run: data kept in $data" >&2; else rm -rf "$data"; fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

home="$data/home"
if [ "$real_home" = 1 ]; then home="$HOME"; fi
wayland="${WAYLAND_DISPLAY:-}"
if [ -n "$wayland" ] && [ "${wayland#/}" = "$wayland" ]; then
  wayland="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$wayland"
fi

namespaces=(--user --map-current-user --pid --fork --kill-child --mount-proc)
if [ "$network" = 0 ]; then namespaces+=(--net); fi

# setpriv ties unshare to this shell: if the shell is killed outright, unshare gets SIGKILL too.
setpriv --pdeathsig KILL -- unshare "${namespaces[@]}" -- env \
  HOME="$home" \
  XDG_CONFIG_HOME="$data/config" XDG_DATA_HOME="$data/share" \
  XDG_STATE_HOME="$data/state" XDG_CACHE_HOME="$data/cache" \
  XDG_RUNTIME_DIR="$data/run" WAYLAND_DISPLAY="$wayland" \
  DBUS_SESSION_BUS_ADDRESS="disabled:" \
  PATH="$data/bin:$PATH" BROWSER="$data/bin/xdg-open" \
  PATCHWORK_INSTANCE_LABEL="$label" \
  "$binary" "$@" &
runner=$!

# The app is the namespace's PID 1, the only child of unshare.
for _ in $(seq 50); do
  app="$(cat /proc/"$runner"/task/*/children 2>/dev/null | tr -s ' ' '\n' | grep -m1 . || true)"
  [ -n "$app" ] && break
  sleep 0.1
done
echo "isolated-run: app pid ${app:-unknown}, data in $data" >&2

millis() { local now="${EPOCHREALTIME//[.,]/}"; echo $((now / 1000)); }
started=$(millis)
while kill -0 "$runner" 2>/dev/null; do
  elapsed=$(($(millis) - started))
  if [ "$sample" = 1 ] && [ -n "$app" ]; then
    rss=$(awk '/^RssAnon/ {print int($2/1024)}' /proc/"$app"/status 2>/dev/null || true)
    if [ -n "$rss" ]; then printf '%d.%d %s\n' $((elapsed / 1000)) $((elapsed % 1000 / 100)) "$rss"; fi
  fi
  if [ "$seconds" != 0 ] && [ "$elapsed" -ge $((seconds * 1000)) ]; then break; fi
  sleep 0.5
done
