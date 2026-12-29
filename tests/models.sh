#!/usr/bin/env bash
# The Models page: hardware, and a download that is paused, resumed, cut off and
# refused. The files come from a slow server of our own.
#   SHOTS=folder nix develop -c tests/models.sh
cd "$(dirname "$0")/.." && . tests/desktop.sh
shots=${SHOTS:-$work}
failed=0
check() { local name=$1; shift; if "$@"; then echo "ok   $name"; else echo "FAIL $name"; failed=1; fi; }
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

# A computer with a large graphics card.
cat > "$work/llama-server" <<'C'
#!/bin/sh
echo "Available devices:"
[ -e "$0.none" ] || echo "  Vulkan0: NVIDIA GeForce RTX 5090 (32607 MiB, 25120 MiB free)"
C
chmod +x "$work/llama-server"
config="$work/home/.config/kammil/config.toml" models="$work/home/.local/share/kammil/models"
mkdir -p "$(dirname "$config")" "$models"
printf '[ai]\nllama_server = "%s"\n' "$work/llama-server" > "$config"

# 20 MB each second. `mode` can say: cut (hang up after 5 MB), gone (404).
cat > "$work/server.py" <<'C'
import http.server, sys, time
folder = sys.argv[1]
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        mode = open(folder + "/mode").read().strip()
        start = int(self.headers["Range"].split("=")[1].split("-")[0])
        print("from", start, mode, file=log, flush=True)
        if mode == "gone":
            return self.send_error(404)
        self.send_response(206); self.send_header("Content-Length", str(40 << 30)); self.end_headers()
        try:
            for _ in range(5 if mode == "cut" else 100000):
                self.wfile.write(bytes(1000000)); time.sleep(0.05)
        except OSError:
            pass
        self.close_connection = True
    def log_message(self, *_): pass
log = open(folder + "/requests", "w")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
open(folder + "/port", "w").write(str(server.server_port))
server.serve_forever()
C
echo ok > "$work/mode"
clean python3 -I "$work/server.py" "$work" & pids+=($!)
wait_for 5 test -s "$work/port"

KAMMIL_FIXED=" and more" on_bus "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
app() {
  on_bus env GTK_A11Y=none ADW_DEBUG_COLOR_SCHEME=${SCHEME:-prefer-dark} KAMMIL_DOWNLOADS="http://127.0.0.1:$(cat "$work/port")" \
    "$bin/kammil-app" models 2>> "$work/app.log" & app=$!
  wait_for 10 sh -c "NIRI_SOCKET='$niri_socket' niri msg windows | grep -q Kammil.Settings"
  sleep 1.6
}
close() {
  kill $(pgrep -P $app) $app 2>/dev/null; wait $app 2>/dev/null
  wait_for 5 sh -c "! NIRI_SOCKET='$niri_socket' niri msg windows | grep -q Kammil.Settings"
}
size() { cat "$models"/*.part 2>/dev/null | wc -c; }
shot() { sleep 0.4; inner grim "$shots/models-$1.png"; }
press() { outer "$bin/vkey" "$1"; }

truncate -s 2300000000 "$models/Qwen3.5-9B-Base.Q4_K_M.part"
app
shot card
close
rm "$models"/*
# Without a card the smallest model is recommended, which also fits a small /tmp.
touch "$work/llama-server.none"
app
shot start
press '<Tab>'; press '<Enter>' # from the list of pages to the first button
check "a download starts" wait_for 5 sh -c "cat '$models'/*.part | head -c 9000000 | [ \$(wc -c) = 9000000 ]"
sleep 2; shot running
press '<Enter>'; sleep 0.5; was=$(size); sleep 0.7
check "pausing stops it and keeps what is there" test "$(size)" = "$was" -a "$was" -gt 9000000
shot paused
close
echo cut > "$work/mode"
app
shot reopened
press '<Tab>'; press '<Tab>'; press '<Enter>' # the first one discards
check "it goes on from there after a restart" wait_for 5 grep -q "from $was cut" "$work/requests"
check "and after each lost connection" wait_for 8 sh -c "[ \$(grep -c cut '$work/requests') -ge 4 ]"
shot reconnecting
echo gone > "$work/mode"
check "a refusal is final" wait_for 8 grep -q gone "$work/requests"
sleep 1.2; shot refused
check "and asked for only once" test "$(grep -c gone "$work/requests")" = 1
echo ok > "$work/mode"
press '<Enter>'
check "Retry tries again" wait_for 5 sh -c "tail -1 '$work/requests' | grep -q ok"
press '<Enter>'
check "no warnings" test ! -s "$work/app.log"
head -5 "$work/app.log"
[ $failed = 0 ] || cat "$work/requests"
exit $failed
