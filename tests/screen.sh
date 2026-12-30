#!/usr/bin/env bash
# The text around the field: read when that is switched on, and never more than
# was allowed.
#   nix develop -c tests/screen.sh [chat]
#   nix develop .#apps -c tests/screen.sh firefox|chromium|extension
app=${1:-chat}
# The extension knows only one port. A Kammil in use has it already, so the test
# gets a network of its own.
if [ "$app" = extension ] && [ -z "$OWN_NETWORK" ] && (: < /dev/tcp/127.0.0.1/41877) 2> /dev/null; then
  OWN_NETWORK=1 exec unshare --map-current-user --net --keep-caps sh -c 'ip link set lo up && exec "$@"' sh "$0" "$@"
fi
cd "$(dirname "$0")/.." && . tests/desktop.sh
failed=0
check() { local name=$1; shift; if "$@"; then echo "ok   $name"; else echo "FAIL $name"; failed=1; fi; }
vkey() { outer "$bin/vkey" --delay 40 "$@"; }
bus="unix:path=$rt/bus"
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
on_bus "$KAMMIL_ATSPI/at-spi-bus-launcher" --launch-immediately 2> "$work/atspi.log" &
shared() {
  on_bus gdbus call --session -d org.a11y.Bus -o /org/a11y/bus -m org.freedesktop.DBus.Properties.Get \
    org.a11y.Status IsEnabled | grep -q "$1"
}
wait_for 5 shared false || cat "$work/atspi.log"

export FAKE_AI=$work/ai; mkdir -p "$FAKE_AI" "$work/home/.config/kammil"
config=$work/home/.config/kammil/config.toml
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
clean "$PWD/tests/fake_ai.py" --port "$port" &
settings() { # CONTEXT...
  printf '[ai]\nservice = "openai"\nopenai_url = "http://127.0.0.1:%s/v1"\nopenai_model = "fake"\n[context]\n' "$port" > "$config"
  printf '%s\n' "$@" >> "$config"
}
reload() {
  settings "$@"
  on_bus gdbus call --session -d io.github.abdulrahman1s.Kammil -o /io/github/abdulrahman1s/Kammil \
    -m io.github.abdulrahman1s.Kammil.Reload > /dev/null
  sleep 0.5
}
asked() { tail -n 1 "$FAKE_AI/asked"; }
knows() { asked | grep -q "$1"; }
unknown() { ! knows "$1"; }
settings 'screen = true' 'cloud_screen = true'
KAMMIL_LOG=debug on_bus "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
check "switched on, programs are asked to share" wait_for 3 shared true

cat > "$work/chat.html" <<'C'
<!doctype html><meta charset=utf-8><title>Chat</title><body>
<style>aside { position:fixed; top:0; height:100vh; width:180px } body { margin:0 200px }</style>
<nav><a href=#>Home of the site</a></nav>
<aside style="left:0"><p>Omar: from another chat</p></aside><aside style="right:0"><p>About this contact</p></aside>
<p>Khaled: Are you coming to the <a href=#>barbecue</a> on Saturday?</p><p>Khaled: هات معاك التلج</p>
<div hidden>A closed drawer</div><button>Attach a file</button>
<input type=password value=hunter2><input value="4111 card number">
<div style="height:3000px"></div><p>Far below the window</p>
<textarea id=e style="position:fixed;bottom:30px;left:200px;right:200px;height:60px"></textarea>
<script>e.focus()</script>
C
page=file://$work/chat.html
case $app in
  firefox) mkdir -p "$work/profile"
    printf 'user_pref("%s", %s);\n' browser.aboutwelcome.enabled false datareporting.policy.dataSubmissionEnabled false \
      browser.shell.checkDefaultBrowser false app.normandy.enabled false > "$work/profile/user.js"
    on_bus env MOZ_ENABLE_WAYLAND=1 firefox --no-remote --profile "$work/profile" "$page" ;;
  chromium|extension)
    if [ $app = chromium ]; then share=--force-renderer-accessibility=complete
    else share="--load-extension=$PWD/browser --disable-features=DisableLoadExtensionCommandLineSwitch"; fi
    on_bus chromium --user-data-dir="$work/profile" --no-first-run --no-default-browser-check --disable-sync \
    --password-store=basic --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 \
    $share ${SOFTWARE:+--disable-gpu} ${CI:+--no-sandbox} "$page" ;;
  *) on_bus "$bin/textwin" chat "$work/text" ;;
esac > "$work/app.log" 2>&1 &
wait_for 40 grep -q active=true "$work/daemon.log" || { tail "$work/app.log"; exit 1; }
sleep 2

vkey 'Hello'; sleep 0.7
check "the message above the field is known" knows 'Are you coming to the barbecue on Saturday'
check "Arabic too" knows 'هات معاك التلج'
for secret in hunter2 4111 'A closed drawer' 'Attach a file' 'Home of the site' 'Far below' 'from another chat' 'About this contact'; do
  check "but not \"$secret\"" unknown "$secret"
done
check "the text itself is there once" [ "$(asked | grep -o '>Hello<' | wc -l)" = 1 ]
grep -E 'text (around|from)|browser ext' "$work/daemon.log" | tail -n 2 | cut -d' ' -f4-
check "the log says nothing of it" sh -c "! grep -q barbecue '$work/daemon.log'"

reload 'screen = true'
vkey ' the'; sleep 0.7
check "nothing for a cloud service without its own switch" unknown barbecue
check "and programs may stop sharing" wait_for 3 shared false

reload 'screen = false' 'cloud_screen = true'
vkey ' end'; sleep 0.7
check "switched off, nothing is known" unknown barbecue
check "nor asked for" shared false
[ $failed = 0 ] || { grep -v caret "$work/daemon.log" | cut -d' ' -f4- | tail -n 25; asked; }
exit $failed
