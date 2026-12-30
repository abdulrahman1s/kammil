#!/usr/bin/env bash
# The settings app and the daemon on a private bus, with made-up statistics.
#   SHOTS=folder nix develop -c tests/settings.sh
cd "$(dirname "$0")/.." && . tests/desktop.sh
shots=${SHOTS:-$work}
failed=0
check() { local name=$1; shift; if "$@"; then echo "ok   $name"; else echo "FAIL $name"; failed=1; fi; }
bus="unix:path=$rt/bus"
# The usual settings of a bus would start desktop services of this machine.
cat > "$work/bus.conf" <<C
<busconfig>
  <type>session</type>
  <listen>$bus</listen>
  <policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy>
</busconfig>
C
inner dbus-daemon --config-file="$work/bus.conf" --nofork 2> "$work/bus.log" &
wait_for 5 test -S "$rt/bus"
on_bus() { inner env DBUS_SESSION_BUS_ADDRESS="$bus" "$@"; }
name=io.github.abdulrahman1s.Kammil
path=/io/github/abdulrahman1s/Kammil
call() { on_bus gdbus call --session -d $name -o $path -m "$@"; }
paused() { call org.freedesktop.DBus.Properties.Get $name Paused; }

data="$work/home/.local/share/kammil" config="$work/home/.config/kammil/config.toml"
mkdir -p "$data" "$(dirname "$config")"
for i in $(seq 0 75); do
  words=$(( (i * i * 37 + 11) % 290 )); [ $((i % 9)) = 4 ] && continue
  echo "[days.$(date -d "-$i days" +%F)]"
  echo "completions = $((words / 3 + 1))"; echo "words = $words"; echo "characters = $((words * 5))"
done > "$data/statistics.toml"
printf test | on_bus gnome-keyring-daemon --unlock --components=secrets > /dev/null 2> "$work/keyring.log" &
wait_for 5 on_bus gdbus call --session -d org.freedesktop.secrets -o /org/freedesktop/secrets -m org.freedesktop.DBus.Peer.Ping > /dev/null
# Until it is unlocked, asking for a key opens a password prompt.
wait_for 10 sh -c "XDG_RUNTIME_DIR='$rt' DBUS_SESSION_BUS_ADDRESS='$bus' gdbus call --session -d org.freedesktop.secrets \
  -o /org/freedesktop/secrets/aliases/default -m org.freedesktop.DBus.Properties.Get \
  org.freedesktop.Secret.Collection Locked | grep -q false"
echo 'collect = true' > "$config"
echo 'instructions = "I write in English and Arabic. Friendly, short sentences."' >> "$config"

KAMMIL_LOG=debug KAMMIL_FIXED=" and more words" on_bus "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
wait_for 5 paused
check "not paused at first" grep -q false <(paused)
call $name.Toggle > /dev/null
check "Toggle pauses" wait_for 2 sh -c "sleep 0.1; grep -q paused=true '$work/daemon.log'"
call $name.Toggle > /dev/null

today() { sed -n "/$(date +%F)/,/^$/p" "$data/statistics.toml" | grep "^$1" | head -1 | tr -dc 0-9; }
was=$(today words)
inner "$bin/textwin" view "$work/text" 2> /dev/null & window=$!
wait_for 10 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=true'"
outer "$bin/vkey" 'Hello my dear'; sleep 0.4; outer "$bin/vkey" '<Tab>'; sleep 0.1; outer "$bin/vkey" '<Tab>'
check "accepted words are counted" wait_for 4 sh -c "[ \$(sed -n '/$(date +%F)/,/^\$/p' '$data/statistics.toml' | grep ^words | head -1 | tr -dc 0-9) = $((was + 2)) ]"
kill $(pgrep -P $window) $window 2>/dev/null
check "what was written is kept" wait_for 5 test -s "$data/history.bin"
check "and encrypted" sh -c "! grep -qaE 'Hello|more|TextWin' '$data/history.bin'"
grep "typing history" "$work/daemon.log"
check "nothing written is logged" sh -c "! grep -q Hello '$work/daemon.log'"

for page in ${PAGES:-setup general personalization replacements shortcuts apps statistics about}; do
  on_bus env GTK_A11Y=none ADW_DEBUG_COLOR_SCHEME=${SCHEME:-prefer-dark} "$bin/kammil-app" $page 2> "$work/app-$page.log" & app=$!
  wait_for 10 sh -c "NIRI_SOCKET='$niri_socket' niri msg windows | grep -q Kammil.Settings"
  sleep 1.6
  inner grim "$shots/$page.png"
  check "$page opens without warnings" test ! -s "$work/app-$page.log"
  head -5 "$work/app-$page.log"
  kill $(pgrep -P $app) $app 2>/dev/null; wait $app 2>/dev/null
  wait_for 5 sh -c "! NIRI_SOCKET='$niri_socket' niri msg windows | grep -q Kammil.Settings"
done
exit $failed
