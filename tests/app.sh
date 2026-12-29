#!/usr/bin/env bash
# What a real app tells an input method, and how the hint looks in it.
#   nix develop -c tests/app.sh NAME OUTDIR COMMAND [ARGS...]
# {home} in an argument becomes the app's throwaway home directory.
cd "$(dirname "$0")/.." && . tests/desktop.sh
name=$1 out=$2; shift 2
home=$work/home; mkdir -p "$home"; echo -n > "$home/note.txt"
# With KAMMIL_MODEL and KAMMIL_LLAMA_SERVER set, the real AI answers.
[ -n "$KAMMIL_MODEL" ] || export KAMMIL_FIXED=" and more words"
text=${TEXT:-Hello there}
KAMMIL_LOG=debug inner "$bin/kammil-daemon" 2> "$work/daemon.log" &
[ -z "$KAMMIL_MODEL" ] || wait_for 20 grep -q 'model loaded' "$work/daemon.log"
wait_for 5 grep -q ready "$work/daemon.log"
inner env HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" \
  XDG_CACHE_HOME="$home/.cache" XDG_STATE_HOME="$home/.state" "${@//\{home\}/$home}" > "$work/app.log" 2>&1 &
# Keys for a first-run screen, e.g. PRE='<Tab><Enter>'
[ -z "$PRE" ] || { wait_for 15 sh -c "XDG_RUNTIME_DIR=$rt NIRI_SOCKET=$niri_socket niri msg windows | grep -q Title"
  sleep 4; outer "$bin/vkey" --delay 200 "$PRE"; sleep 2; inner grim "$out/$name-0.png"; }
wait_for 12 grep -q active=true "$work/daemon.log" || echo "$name: no text field became active"
sleep 1.5
outer "$bin/vkey" --delay 60 "$text"; sleep 0.4
inner grim "$out/$name-1.png"
outer "$bin/vkey" --delay 60 '<Tab>'; sleep 0.4
inner grim "$out/$name-2.png"
outer "$bin/vkey" --delay 60 '<Tab>x'; sleep 0.4
inner grim "$out/$name-3.png"
echo "== $name"
inner niri msg windows | grep -E "Title|App ID"
[ -z "$KAMMIL_MODEL" ] || grep -oE "ms=[0-9]+ .*|hint shown.*|failed.*" "$work/daemon.log" | sort | uniq -c | sort -rn | head -20
grep -E "caret|field|taken" "$work/daemon.log" | cut -d' ' -f4- | tail -${LINES_SHOWN:-9}
[ -z "$DEBUG" ] || tail -5 "$work/app.log"
