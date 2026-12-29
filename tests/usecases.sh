#!/usr/bin/env bash
# What happens to somebody who writes all day: two windows, changed minds, an AI
# that is slow, fails or crashes, and a cloud service that must not see too much.
#   nix develop -c tests/usecases.sh local|cloud
cd "$(dirname "$0")/.." && . tests/desktop.sh
failed=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; failed=1; }
check() { local name=$1; shift; if "$@"; then ok "$name"; else bad "$name"; fi; }
expect() { # NAME WANTED [FILE]
  wait_for 3 sh -c "[ \"\$(cat '${3:-$work/text}')\" = \"\$1\" ]" sh "$2" 2>/dev/null && ok "$1" \
    || bad "$1: wanted '$2', got '$(cat "${3:-$work/text}")'"
}
vkey() { outer "$bin/vkey" "$@"; }
hints() { grep -c 'hint shown' "$work/daemon.log"; }
next_hint() { # NAME KEYS...: waits for a hint that comes after these keys
  local name=$1 n; shift; n=$(hints); vkey "$@"
  wait_for 4 sh -c "[ \$(grep -c 'hint shown' '$work/daemon.log') -gt $n ]" && sleep 0.15 && ok "$name" || bad "$name"
}
no_hint() { # NAME KEYS...: these keys bring none
  local name=$1 n; shift; sleep 0.3; n=$(hints); vkey "$@"; sleep 0.5
  [ "$(hints)" = "$n" ] && ok "$name" || bad "$name"
}
focused() { inner niri msg --json focused-window | jq '.id // 0'; }
open_window() { # KIND FILE
  local last; last=$(focused)
  inner "$bin/textwin" "$1" "$2" 2>> "$work/textwin.log" & window=$!
  wait_for 10 test -e "$2"
  for _ in $(seq 100); do [ "$(focused)" != "$last" ] && break; sleep 0.05; done; sleep 0.3
  wait_for 10 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=true'"
}

export FAKE_AI=$work/ai; mkdir -p "$FAKE_AI" "$work/home/.config/kammil"
config=$work/home/.config/kammil/config.toml
fake=$PWD/tests/fake_ai.py
if [ "$1" = cloud ]; then
  port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
  clean "$fake" --port "$port" & 
  printf '[ai]\nservice = "openai"\nopenai_url = "http://127.0.0.1:%s/v1"\nopenai_model = "fake"\n' "$port" > "$config"
  printf '[context]\nwindow = true\nhistory = true\n' >> "$config"
  start=()
else
  start=(env KAMMIL_MODEL="$work/model.gguf" KAMMIL_LLAMA_SERVER="$fake")
fi
KAMMIL_LOG=debug inner "${start[@]}" "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
open_window view "$work/text"

if [ "$1" = cloud ]; then
  next_hint "a service without a key or a keyring" 'Hello'
  vkey '<Tab>'; expect "and its hint is taken" "Hello and"

  echo 1.5 > "$FAKE_AI/delay"
  vkey ' x'; vkey --delay 10 'yz, typing goes on'
  expect "a slow service does not hold up typing" "Hello and xyz, typing goes on"
  n=$(hints); sleep 2.5
  check "and only its last answer is shown" [ "$(($(hints) - n))" = 1 ]
  vkey '<Ctrl+a>' 'q'; vkey '<Tab>'
  expect "Tab is Tab until the hint is there" "q	"
  rm "$FAKE_AI/delay"; sleep 2

  touch "$FAKE_AI/down"
  no_hint "an error brings no hint" '<Ctrl+a>' 'I can still write'
  expect "but typing works" "I can still write"
  check "and the reason is logged" grep -q 'no completion' "$work/daemon.log"
  rm "$FAKE_AI/down"
  next_hint "hints are back when the service is" ' this'

  kill $(pgrep -P $window) $window 2>/dev/null
  wait_for 5 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=false'"
  open_window password "$work/password"
  vkey 'hunter2'; expect "a password is typed" "hunter2" "$work/password"
  sleep 0.5
  check "the service was asked about the text" grep -q 'I can still write' "$FAKE_AI/asked"
  check "but never saw the password" sh -c "! grep -q hunter '$FAKE_AI/asked'"
  check "nor the title of the window" sh -c "! grep -q textwin '$FAKE_AI/asked'"
  check "and no text is in the log" sh -c "! grep -qE 'still write|hunter' '$work/daemon.log'"
  exit $failed
fi

no_hint "none while the model's drive is missing" 'Hi'
touch "$work/model.gguf"; sleep 5
next_hint "a hint once it is there" '<Ctrl+a>' 'Hello'
vkey '<Tab>'; expect "is taken" "Hello and"
vkey '<Ctrl+z>'; expect "and undone" "Hello"
vkey '<Ctrl+a>' 'New text'; expect "replacing everything" "New text"
next_hint "a new line" '<Enter>' 'and a second one'
vkey '<Tab><Tab>'; expect "goes on" "New text
and a second one and more"

vkey '<Ctrl+a>' 'one two'; sleep 0.3
no_hint "none inside a word" '<Left>'
vkey 'w<Tab>'; expect "where Tab stays Tab" "one tww	o"

next_hint "Esc" '<Ctrl+a>' 'Dear Omar'
no_hint "sends hints away" '<Esc>' ', thanks'
vkey '<Tab>'; expect "and Tab is Tab again" "Dear Omar, thanks	"
sleep 5
next_hint "for five seconds" 'for'

# Only writing brings hints.
vkey '<Ctrl+a>' 'Meet me at the station'; sleep 0.3
no_hint "none for selecting, copying and moving" '<Ctrl+a>' '<Ctrl+c>' '<Right>' '<Left><Right>'
no_hint "none for pasting" '<Ctrl+v>'
expect "but the text is there" "Meet me at the stationMeet me at the station"
no_hint "none for erasing" '<Backspace><Backspace>'
no_hint "none for undoing" '<Ctrl+z><Ctrl+z>'
next_hint "and one for the next letter" ' a'
vkey '<Tab>'; sleep 0.2

open_window view "$work/second"; first=$(cat "$work/text")
next_hint "another window" 'Here'
vkey '<Tab>'; expect "gets its own text" "Here and" "$work/second"
expect "and the first one none of it" "$first"
kill $(pgrep -P $window) $window 2>/dev/null; sleep 0.5
next_hint "back in the first window" ' you'
vkey '<Tab>'; expect "it goes on there" "${first} you and"

for p in $(ours); do grep -qsz fake_ai "/proc/$p/cmdline" && kill -9 "$p"; done
vkey ' while the AI is gone'; expect "typing while the AI crashes" "$first you and while the AI is gone"
next_hint "and it starts again by itself" ' now'
vkey '<Tab>'; expect "with hints" "$first you and while the AI is gone now and"
exit $failed
