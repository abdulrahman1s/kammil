#!/usr/bin/env bash
# Emoji, corrections, other words and hints inside a line.
#   SHOTS=folder nix develop -c tests/aids.sh [view|entry]
cd "$(dirname "$0")/.." && . tests/desktop.sh
kind=${1:-view}
shots=${SHOTS:-$work}
failed=0
expect() { # NAME WANTED
  local got i
  for i in $(seq 60); do
    got=$(cat "$work/text"); [ "$got" = "$2" ] && { echo "ok   $1"; return; }
    sleep 0.05
  done
  echo "FAIL $1: wanted '$2', got '$got'"; failed=1
}
vkey() { outer "$bin/vkey" --delay 30 "$@"; }
shot() { sleep 0.4; inner grim "$shots/$kind-$1.png"; }
mkdir -p "$work/home/.config/kammil"
config="$work/home/.config/kammil/config.toml"
cat > "$config" <<'C'
[replacements]
omw = "On my way!"
day = "It is {date:%Y}"
cl = "<{clipboard}>"
dear = "Dear {cursor}, bye"
ar = "شكرًا {cursor} جزيلا"
C
KAMMIL_LOG=debug KAMMIL_FIXED="${FIXED- and more words}" inner "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
inner "$bin/textwin" "$kind" "$work/text" 2> "$work/textwin.log" &
wait_for 10 sh -c "tail -n 3 '$work/daemon.log' | grep -q 'active=true'"

vkey 'I will recieve '; wait_for 10 grep -q 'spelling.*useful=true' "$work/daemon.log"; shot typo
vkey '<Tab>'; expect "Tab corrects a word" "I will receive "
vkey 'it :tad'; shot emoji
vkey '<Tab>'; expect "Tab inserts an emoji" "I will receive it 🎉"
vkey ' :smil'; sleep 0.2; vkey '<Down>'; sleep 0.1; vkey '<Down>'; shot emoji-second; vkey '<Tab>'
sleep 0.4; got=$(cat "$work/text"); rest=${got#I will receive it 🎉 }
[ "$rest" != "$got" ] && [ -n "$rest" ] && [[ $rest != *:* ]] && echo "ok   arrow keys choose ($rest)" || { echo "FAIL arrow keys: '$got'"; failed=1; }
# Typos close together, and one that is found later.
n=$(grep -c 'spelling.*useful=true' "$work/daemon.log"); vkey '<Ctrl+a>' 'I will recive the lettr '
wait_for 5 sh -c "[ \$(grep -c 'spelling.*useful=true' '$work/daemon.log') -ge $((n + 2)) ]"; sleep 0.2; vkey '<Tab>'; expect "a second mistake is corrected too" "I will recive the letter "
vkey '<Ctrl+a>' 'I recieve it'; sleep 0.2; vkey '<Backspace><Backspace>'; sleep 0.3; vkey '<Tab>'; expect "going back to a mistake" "I receive "
# The user's own shortcuts.
vkey '<Ctrl+a>' 'ok omw'; shot shortcut; vkey '<Tab>'; expect "Tab takes the phrase of a shortcut" "ok On my way!"
vkey '<Ctrl+a>' 'ok omw see'; expect "typing on keeps the shortcut" "ok omw see"
vkey '<Ctrl+a>' 'ok omw'; sleep 0.3; vkey '<Esc>'; sleep 0.1; vkey ' x'; expect "Esc keeps it too" "ok omw x"
sleep 5 # Esc pauses the field
vkey '<Ctrl+a>' 'ok omw'; sleep 0.3; vkey '<Tab>'; sleep 1; vkey '<Backspace>'; expect "Backspace takes it back" "ok omw"
vkey '<Backspace>'; expect "and then erases" "ok om"
vkey '<Ctrl+a>' 'day'; sleep 0.3; vkey '<Tab>'; expect "a date" "It is $(date +%Y)"
vkey '<Ctrl+a><Ctrl+c>' 'cl'; sleep 0.5; vkey '<Tab>'; expect "the clipboard" "<It is $(date +%Y)>"
vkey '<Ctrl+a>' 'a dear'; sleep 0.3; vkey '<Tab>'; sleep 0.3; vkey 'Omar'; expect "the caret goes into the phrase" "a Dear Omar, bye"
vkey '<Ctrl+a>' 'a dear'; sleep 0.3; vkey '<Tab>'; sleep 0.5; vkey '<Backspace>'; expect "and Backspace takes back both sides" "a dear"
vkey '<Ctrl+a>' 'ar'; sleep 0.3; vkey '<Tab>'; sleep 0.3; vkey 'x'; expect "also from right to left" "شكرًا x جزيلا"
# Backspace after a correction, and a word to learn.
vkey '<Ctrl+a>' 'I will recieve '; sleep 0.5; vkey '<Tab>'; expect "a correction" "I will receive "
vkey '<Backspace>'; expect "is taken back" "I will recieve "
sleep 0.3; vkey 'it recieve '; sleep 0.5; vkey '<Down>'; shot learn; vkey '<Tab>'; expect "learning changes no text" "I will recieve it recieve "
wait_for 3 grep -q recieve "$config" && echo "ok   and is kept" || { echo "FAIL not in the settings"; failed=1; }
n=$(grep -c 'spelling.*useful=true' "$work/daemon.log"); vkey 'or recieve '; sleep 0.5
[ "$(grep -c 'spelling.*useful=true' "$work/daemon.log")" = "$n" ] && echo "ok   and no longer corrected" || { echo "FAIL corrected again"; failed=1; }
# A computer has its mouse all the time, but each vkey brings and removes one.
vkey '<wait:60000>' & sleep 0.3
# With the mouse: the row below the first one, wherever the list is.
vkey '<Ctrl+a>' 'so :joy'; sleep 0.4
read -r x y h < <(sed -n 's/.*Caret { x: \([0-9]*\), y: \([0-9]*\), width: [0-9]*, height: \([0-9]*\).*/\1 \2 \3/p' "$work/daemon.log" | tail -1)
row() { echo "$((x + 16 + 40)):$((y + 16 + h + 8 + $1 * 28 + 12))"; } # 16 is the gap around windows
vkey "<move:$(row 1)>"; shot mouse
vkey "<click:$(row 1)>"; expect "a click takes a choice" "so 😹"
vkey ' ok'; expect "and typing goes on" "so 😹 ok"
vkey '<Ctrl+a>' '<Backspace>'; sleep 0.2
vkey 'a good day'; sleep 0.2; vkey '<Ctrl+Left>'; sleep 0.1; vkey '<Left>'; sleep 0.1; vkey '<Ctrl+Shift+Left>'; sleep 0.7; shot words
vkey '2'; expect "a number swaps the selected word" "a second day"
vkey '<End>'; vkey '<Ctrl+Left>'; sleep 0.1; vkey '<Left>'; sleep 0.3; vkey 's'; sleep 0.3; shot inside
vkey '<Tab>'; expect "a hint inside a line" "a seconds and day"
exit $failed
