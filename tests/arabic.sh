#!/usr/bin/env bash
# Hints in right-to-left and mixed text, typed on the Arabic layout.
#   SHOTS=folder nix develop -c tests/arabic.sh
cd "$(dirname "$0")/.." && . tests/desktop.sh
shots=${SHOTS:-$work}
failed=0
vkey() { outer "$bin/vkey" --delay 40 "$@"; }
shot() { inner grim "$shots/arabic-$1.png"; }
expect() { # NAME WANTED
  wait_for 3 sh -c "[ \"\$(cat '$work/text')\" = '$2' ]" && echo "ok   $1" || { echo "FAIL $1: '$(cat "$work/text")'"; failed=1; }
}
drawn() { # NAME WANTED: how the last hint was drawn
  sleep 0.4; local last; last=$(grep drawn "$work/daemon.log" | tail -1)
  [[ $last = *"$2"* ]] && echo "ok   $1" || { echo "FAIL $1: ${last##*DEBUG}"; failed=1; }
}
KAMMIL_LOG=debug KAMMIL_FIXED="عليكم ورحمة الله" inner "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
inner "$bin/textwin" view "$work/text" 2> "$work/textwin.log" &
wait_for 10 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=true'"

vkey '<Alt+l>' 'hgsghl '; expect "Arabic letters" "السلام "
drawn "the hint grows to the left" "rtl=true inline=true"; shot hint
vkey '<Tab>'; expect "Tab takes one Arabic word" "السلام عليكم"
drawn "and the rest follows" "rtl=true inline=true"
vkey '<Shift+Tab>'; expect "Shift+Tab takes everything" "السلام عليكم ورحمة الله"
vkey '`'; expect "the grave key writes its Arabic letter" "السلام عليكم ورحمة اللهذ"
vkey '<Alt+l>' ' hello '; drawn "Arabic after English, right to left" "rtl=true inline=true"; shot mixed
vkey '<Ctrl+a>' '<Backspace>' 'hello '; drawn "Arabic after English, left to right" "rtl=false inline=true"; shot english
exit $failed
