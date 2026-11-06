#!/bin/sh
# Rebuilds and restarts the shell whenever a source file changes (amane's CLI does
# this with `amane dev`; this project builds with plain cargo instead).
# Stop the installed shell first: only one amane app can own the IPC socket.
set -u
cd "$(dirname "$0")/.."

pid=""
stop() { [ -n "$pid" ] && kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; pid=""; }
trap 'stop; exit 0' INT TERM

stamp="$(mktemp)"
while :; do
    touch "$stamp"
    if cargo build; then
        stop
        ./target/debug/hyprland-shell &
        pid=$!
    fi
    # wait for the next change under src/ or assets/
    if command -v inotifywait >/dev/null 2>&1; then
        inotifywait -qq -r -e close_write,create,delete,move src assets Cargo.toml
    else
        while [ -z "$(find src assets Cargo.toml -newer "$stamp" -print -quit)" ]; do sleep 1; done
    fi
done
