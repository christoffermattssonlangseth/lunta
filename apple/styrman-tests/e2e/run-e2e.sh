#!/bin/zsh
# End-to-end check of the Agent panel's client against a throwaway Styrman daemon built from a Styrman checkout
# (read only). Usage: run-e2e.sh <styrman checkout> <scratch dir>
# Everything Styrman writes goes under <scratch dir>: its own HOME (with "Lunta Agent", "other" and "plain"),
# STYR_HOME, socket and ports (47391-47393, never 4719), Tailscale and LAN off, STYR_NO_LAUNCH=1 (no agent, terminal
# or shell is started). The build goes through `styr turn` with its own CARGO_TARGET_DIR. At the end the daemon is
# stopped and what the check printed is in <scratch dir>/e2e-output.txt; remove the scratch dir (target included) after reading its styrd.log.
set -u
SRC=${1:?styrman checkout}
E=${2:?scratch dir}
HERE=${0:A:h}
LUNTA=${HERE:h:h:h}
mkdir -p "$E"
export CARGO_TARGET_DIR="$E/target"
# the owner's styr serialises heavy work on this laptop
( cd "$SRC" && styr turn -- cargo build -q --locked -p styrd -p styr ) || { echo "build failed"; exit 2 }
BIN="$CARGO_TARGET_DIR/debug"

xcrun swiftc -Onone -parse-as-library -o "$E/lunta-styrman-e2e" \
  "$LUNTA/apple/Shared/StyrmanWire.swift" "$LUNTA/apple/Shared/StyrmanClient.swift" "$HERE/StyrmanE2E.swift" || exit 2

REAL_HOME=$HOME
export HOME="$E/home" STYR_HOME="$E/styrhome" STYR_SOCKET="$E/styrhome/styrd.sock"
export STYR_PORT=47391 STYR_SHARE_PORT=47392 STYR_LAN=0 STYR_LAN_PORT=47393 STYR_TAILSCALE=0 STYR_TAILSCALE_HEAL=0
export STYR_NO_LAUNCH=1 STYR_NO_PROBE=1 E2E_STYR="$BIN/styr"
mkdir -p "$HOME/Lunta Agent" "$HOME/other" "$HOME/plain" "$STYR_HOME"
for r in "Lunta Agent" other; do git -C "$HOME/$r" init -q; done

"$BIN/styrd" > "$E/styrd.log" 2>&1 &
D=$!
trap 'kill $D 2>/dev/null; wait $D 2>/dev/null' EXIT
for i in {1..100}; do [[ -S "$STYR_SOCKET" ]] && break; sleep 0.1; done
sleep 1

# the driver (Lunta's side) keeps the real HOME for its own Keychain item; styr children get the test HOME
# Step 7's revoke comes from this script, the owner's terminal: the driver fakes a Claude session with
# `styr hook claude`, so styrd counts the driver as that agent and rightly refuses it owner-only commands.
# The driver writes the device id to revoke-id; this watcher (a child of the script, not of the driver) runs it.
rm -f "$E/revoke-id" "$E/revoke-out.txt" "$E/revoke-rc"
( while [ ! -e "$E/revoke-id" ]; do sleep 0.2; done
  "$BIN/styr" devices revoke "$(cat "$E/revoke-id")" > "$E/revoke-out.txt" 2>&1; echo $? > "$E/revoke-rc" ) &
W=$!
E2E_DIR="$E" E2E_HOME="$HOME" HOME="$REAL_HOME" "$E/lunta-styrman-e2e" 2>&1 | tee "$E/e2e-output.txt"; rc=${pipestatus[1]}
kill $W $D 2>/dev/null; wait $D 2>/dev/null
grep -iE 'error|warn|panic' "$E/styrd.log" | grep -v 'tailscale' | tail -20
exit $rc
