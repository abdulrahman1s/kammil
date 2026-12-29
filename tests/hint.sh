#!/usr/bin/env bash
# End-to-end: hint, Tab, forwarding, repeat, shortcuts, passwords, crash.
#   nix develop -c tests/hint.sh [view|entry]
cd "$(dirname "$0")/.." && . tests/desktop.sh
kind=${1:-view}
shots=${SHOTS:-}
failed=0
shot() { [ -z "$shots" ] || inner grim "$shots/$kind-$1.png"; }
expect() { # NAME WANTED: polls, as apps handle input at their own pace
  local got i
  for i in $(seq 60); do
    got=$(cat "$work/text"); [ "$got" = "$2" ] && { echo "ok   $1"; return; }
    sleep 0.05
  done
  echo "FAIL $1: wanted '$2', got '$got'"; failed=1
}
start_daemon() {
  KAMMIL_LOG=debug KAMMIL_FIXED=" and more words" inner "$bin/kammil-daemon" 2> "$work/daemon.log" &
  pids+=($!)
  wait_for 5 grep -q ready "$work/daemon.log" || { cat "$work/daemon.log"; exit 1; }
}
# The one in this desktop only; $! would be the subshell around it.
kill_daemon() {
  local p
  for p in $(pgrep -x kammil-daemon); do
    grep -qz "^XDG_RUNTIME_DIR=$rt$" /proc/$p/environ && kill -9 $p && killed=$p
  done
  wait_for 2 test ! -e "/proc/$killed/exe" && echo "ok   daemon $killed killed while the hint shows"
}
start_window() {
  inner "$bin/textwin" "$1" "$work/text" 2> "$work/textwin.log" & window=$!; pids+=($window)
  wait_for 10 test -e "$work/text"
  wait_for 10 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=true'" || tail "$work/daemon.log" "$work/textwin.log"
}
vkey() { outer "$bin/vkey" "$@"; }

start_daemon
start_window "$kind"
vkey 'Hello'; expect "typing" "Hello"
sleep 0.2; shot hint
vkey '<Tab>'; expect "Tab takes one word" "Hello and"
vkey '<Tab>'; expect "Tab again" "Hello and more"
vkey ' wo'; expect "typing through the hint" "Hello and more wo"
vkey '<Tab>'; expect "Tab finishes the word" "Hello and more words"
vkey '`'; expect "grave takes everything" "Hello and more words and more words"
vkey --delay 4 'the quick brown fox jumps over the lazy dog'
expect "fast typing keeps every key in order" "Hello and more words and more wordsthe quick brown fox jumps over the lazy dog"
before=$(cat "$work/text")
vkey '<Backspace>'; expect "Backspace once" "${before%?}"
vkey '<hold:x:700>'; sleep 0.3
n=$(tr -cd x < "$work/text" | wc -c)
[ "$n" -gt 8 ] && echo "ok   held key repeats ($n)" || { echo "FAIL held key repeats ($n)"; failed=1; }
sleep 0.5; n2=$(tr -cd x < "$work/text" | wc -c)
[ "$n2" = "$(tr -cd x < "$work/text" | wc -c)" ] && [ "$n2" -lt 40 ] && echo "ok   and stops" || { echo "FAIL repeat runs on"; failed=1; }
vkey '<Alt+t>'; wait_for 3 test -e "$work/bind" && echo "ok   niri shortcut with a hint showing" || failed=1
before=$(cat "$work/text")
kill_daemon; vkey 'ok'; expect "typing after the daemon was killed" "${before}ok"
echo "--- caret and field reports"; grep -E "caret|field" "$work/daemon.log" | sed 's/^[^ ]* *//' | sort | uniq -c | sort -rn | head -8
kill $(pgrep -P $window) $window 2>/dev/null; wait $window 2>/dev/null; rm "$work/text"

start_daemon
start_window password
vkey 'secret<Tab>'; expect "password typed as is" "secret"
grep -q 'active=true.*secure=true' "$work/daemon.log" && ! grep -q 'keyboard taken' "$work/daemon.log" \
  && echo "ok   password field recognised, no hint" || { echo "FAIL password field"; failed=1; grep field "$work/daemon.log" | tail -2; }
[ $failed = 0 ] || tail -5 "$work/niri.log"
exit $failed
