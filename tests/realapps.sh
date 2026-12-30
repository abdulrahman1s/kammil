#!/usr/bin/env bash
# Real programs, with a fresh profile, in the private desktop.
#   nix develop .#apps -c tests/realapps.sh firefox|chromium|editor
cd "$(dirname "$0")/.." && . tests/desktop.sh
app=$1
shots=${SHOTS:-$work}
failed=0
home=$work/home; mkdir -p "$home"
title() { inner niri msg --json windows | jq -r '.[].title'; }
says() { [ "$(title)" = "$1" ]; }
expect() { # NAME WANTED: the page puts what a field contains into its title
  local wanted=$2
  [ "$app" = editor ] || wanted="$2$suffix"
  if [ "$app" = editor ]; then outer "$bin/vkey" '<Ctrl+s>'; wait_for 3 sh -c "[ \"\$(cat '$home/note.txt')\" = \"\$1\" ]" sh "$2"
  else wait_for 3 says "$wanted"; fi 2>/dev/null \
    && echo "ok   $1" || { echo "FAIL $1: wanted '$wanted', got '$([ "$app" = editor ] && cat "$home/note.txt" || title)'"; failed=1; }
}
vkey() { outer "$bin/vkey" --delay 60 "$@"; sleep 0.3; }
undone() { # NAME WANTED PLAIN: Backspace took back a phrase
  # Firefox does not always tell about its text. Then Backspace has to be a plain
  # one, as it is not known what would be deleted.
  if [ "$app" = firefox ] && wait_for 1 says "$3$suffix" 2>/dev/null; then echo "ok   $1 (one letter)"; return 1; fi
  expect "$1" "$2"
}

mkdir -p "$home/.config/kammil"
printf '[replacements]\nomw = "On my way!"\nsig = "Dear {cursor},\\nbye"\n' > "$home/.config/kammil/config.toml"
KAMMIL_LOG=debug KAMMIL_FIXED=" and more words" inner "$bin/kammil-daemon" 2> "$work/daemon.log" &
wait_for 5 grep -q ready "$work/daemon.log"
page=file://$PWD/tests/page.html
open_app() { # FIELD
  # GitHub's machines forbid Chromium's sandbox; it only opens our own page.
  case $app in
    firefox) mkdir -p "$home/profile"
      printf 'user_pref("%s", %s);\n' browser.aboutwelcome.enabled false datareporting.policy.dataSubmissionEnabled false \
        browser.shell.checkDefaultBrowser false app.normandy.enabled false signon.rememberSignons false \
        toolkit.telemetry.reportingpolicy.firstRun false > "$home/profile/user.js"
      suffix=" — Mozilla Firefox"
      inner env MOZ_ENABLE_WAYLAND=1 firefox --no-remote --profile "$home/profile" "$page#$1" ;;
    chromium) suffix=" - Chromium"
      inner chromium --user-data-dir="$home/profile" --no-first-run --no-default-browser-check --disable-sync \
        --password-store=basic --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 \
        ${SOFTWARE:+--disable-gpu} ${CI:+--no-sandbox} "$page#$1" ;;
    editor) : > "$home/note.txt"; inner gnome-text-editor --standalone "$home/note.txt" ;;
  esac > "$work/app.log" 2>&1 &
  wait_for 40 grep -q active=true "$work/daemon.log" || { echo "FAIL $app never had a text field"; tail -5 "$work/app.log"; title; exit 1; }
  sleep 2
}
suffix=
if [ "$app" = chromium ]; then suffix=" - Chromium"; elif [ "$app" = firefox ]; then suffix=" — Mozilla Firefox"; fi

open_app t
[ "$app" = editor ] && f= || f=t:
vkey 'Hello'; inner grim "$shots/app-$app.png"
vkey '<Tab>'; expect "Tab takes a word" "${f}Hello and"
vkey ' mor'; vkey '<Tab>'; expect "a hint typed along, then taken" "${f}Hello and more"
vkey '<Backspace><Backspace>'; expect "Backspace" "${f}Hello and mo"
inner grim "$shots/app-$app-erased.png"
# Erasing brings no hint, the next letter does.
vkey 'r'; vkey '`'; expect "everything" "${f}Hello and mor and more words"
vkey ' omw'; vkey '<Tab>'
# In the editor, Ctrl+S to look at the text would end the chance to undo.
[ "$app" = editor ] || expect "a shortcut" "${f}Hello and mor and more words On my way!"
vkey '<Backspace>'
if undone "is taken back" "${f}Hello and mor and more words omw" "${f}Hello and mor and more words On my way"; then
  vkey '<Backspace>'; vkey 'w'; vkey '<Tab>'; expect "and offered again" "${f}Hello and mor and more words On my way!"
else vkey '!'; fi
vkey '<Esc>' ' ok<Shift+Left><Shift+Left>'; expect "after Esc" "${f}Hello and mor and more words On my way! ok"
# Two lines, with the caret in the first. A title shows a new line as a space.
[ "$app" = editor ] && nl=$'\n' || nl=' '
sleep 5; vkey '<Ctrl+a>' 'sig'; vkey '<Tab>'; vkey 'Omar'; expect "a caret inside two lines" "${f}Dear Omar,${nl}bye"
vkey '<Esc>' '<Ctrl+a>' 'x'; sleep 5
if [ "$app" != editor ]; then
  # From field to field. The page keeps Tab for that, as no hint shows now.
  vkey '<Right><Tab>'; sleep 5; vkey 'Rich'; vkey '<Tab>'; expect "formatted text" "e:Rich and"
  vkey ' omw'; vkey '<Tab>'; expect "a shortcut in it" "e:Rich and On my way!"
  vkey '<Backspace>'; undone "taken back" "e:Rich and omw" "e:Rich and On my way"
  vkey '<Ctrl+a>' 'sig'; vkey '<Tab>'; vkey 'Omar'; expect "a caret inside two lines there" "e:Dear Omar, bye"
  hints() { grep -c 'hint shown' "$work/daemon.log"; }
  vkey '<Esc>'; vkey '<Tab>'; n=$(hints); vkey 'hunter2'; expect "a password" "p:hunter2"
  tail -n 30 "$work/daemon.log" | grep -q 'secure=true' && echo "ok   is recognised as one" || { echo "FAIL password not recognised"; failed=1; }
  [ "$(hints)" = "$n" ] && echo "ok   and gets no hint" || { echo "FAIL a hint for a password"; failed=1; }
  vkey '<Tab>'; n=$(hints); vkey 'omar'; expect "an e-mail address" "m:omar"
  [ "$(hints)" = "$n" ] && echo "ok   needs no hint" || { echo "FAIL a hint for an e-mail address"; failed=1; }
fi
[ $failed = 0 ] || grep -E 'field|caret' "$work/daemon.log" | cut -d' ' -f4- | tail -12
exit $failed
