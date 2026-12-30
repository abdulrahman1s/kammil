#!/usr/bin/env bash
# What the browser extension reads on sites of different kinds. "yes" must be
# read, "no" must not. The pages only copy how such sites are laid out.
#   nix develop .#apps -c tests/sites.sh [SCRIPT]
cd "$(dirname "$0")/.." || exit 1
script=${1:-browser/read.js}
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# All at once; the answers are collected at the end.
site() { # NAME EXPECTED, with the page as input
  local file=$work/${1// /-} got
  { echo '<!doctype html><meta charset=utf-8><style>
      * { box-sizing:border-box } body { margin:0; height:100vh }
      .row { display:flex; height:100% } .list { width:260px; height:100%; overflow:auto } .main { flex:1; min-width:0 }
      .main { display:flex; flex-direction:column; justify-content:flex-end } .field { height:40px; width:100% }
      </style>'; cat
    echo '<script>window.chrome = { runtime: { sendMessage: async () => {} } }</script><script>'; cat "$script"
    echo '</script><script>const f = document.querySelector("#f") ?? document.querySelector("#host").shadowRoot.querySelector("#f");
      f.focus(); const text = focused() ? around(f) : "no field"; document.documentElement.innerHTML = "<pre id=out></pre>";
      document.querySelector("pre").textContent = "[" + text.replaceAll("\n", "|") + "]";</script>'
  } > "$file.html"
  got=$(HOME=$work timeout 60 chromium --headless=new --user-data-dir="$file" --no-first-run --disable-gpu \
    ${CI:+--no-sandbox} --window-size=1400,900 --dump-dom "file://$file.html" 2> "$file.log" |
    sed -n 's/.*<pre id="out">\[\(.*\)\]<\/pre>.*/\1/p')
  if [ "$got" = "$2" ]; then echo "ok   $1"; else echo "FAIL $1: \"$got\" instead of \"$2\""; fi > "$file.result"
}
chats='<p>no Omar: another chat</p><p>no Khaled: 123456 is your code</p>'

site "chat with a list of chats" 'yes are you coming?|yes on Saturday' <<C &
<div class=row><div class=list>$chats</div><div class=main><p>yes are you coming?</p><p>yes on Saturday</p>
<div style="padding:0 100px"><div id=f contenteditable class=field></div></div></div></div>
C
site "chat with the list on the right" 'yes جاي معانا؟' <<C &
<html dir=rtl><div class=row><div class=list>$chats</div><div class=main><p>yes جاي معانا؟</p><textarea id=f class=field></textarea></div></div>
C
site "chat with channels and members" 'yes who plays tonight?' <<C &
<div class=row><div class=list style="width:70px"><p>no A</p></div><div class=list><p>no general</p></div>
<div class=main><p>yes who plays tonight?</p><div id=f contenteditable class=field></div></div><div class=list><p>no Mona, online</p></div></div>
C
site "thread beside a channel" 'yes the thread' <<C &
<div class=row><div class=list>$chats</div><div class=main><p>no the channel</p><div contenteditable class=field></div></div>
<div class=main style="flex:none;width:400px"><p>yes the thread</p><div id=f contenteditable class=field></div></div></div>
C
site "bar at the bottom of the window" 'yes a message' <<C &
<div class=row><div class=list>$chats</div><div class=main style="justify-content:start"><p>yes a message</p></div></div>
<div style="position:fixed;bottom:0;left:260px;right:0"><textarea id=f class=field></textarea></div>
C
site "answer below a mail" 'yes Can you send the file?|yes Khaled' <<C &
<div class=row><div class=list><p>no Inbox 12</p></div><div class=main style="justify-content:start"><p>yes Can you send the file?</p>
<p>yes Khaled</p><div id=f contenteditable class=field></div></div></div>
C
site "new mail over the inbox" 'yes To: Khaled' <<C &
<div><p>no a mail</p><p>no another mail</p></div>
<div role=dialog style="position:fixed;bottom:0;right:50px;width:500px;height:400px"><p>yes To: Khaled</p><div id=f contenteditable class=field></div></div>
C
site "small chat over a feed" 'yes hi' <<C &
<div><p>no a post</p><p>no a long post that goes on below the chat and does so for the whole width of the window, which is quite wide, so that it is long</p></div>
<div style="position:fixed;bottom:0;right:80px;width:330px;height:450px"><p>yes hi</p><div id=f contenteditable class=field></div></div>
C
site "answer to a post in a window" 'yes the post' <<C &
<div class=row><div class=list><p>no Trends</p></div><div class=main><p>no the feed</p></div></div>
<div aria-modal=true style="position:absolute;top:50px;left:400px;width:600px"><p>yes the post</p><div id=f contenteditable class=field></div></div>
C
site "comment on an issue" 'yes It crashes|yes Me too' <<C &
<div style="display:flex;margin:auto;width:1200px"><div style="flex:1"><div style="height:500px"><p>yes It crashes</p><p>yes Me too</p></div>
<textarea id=f class=field></textarea></div><div style="width:300px"><p>no Labels</p></div></div>
C
site "comment beside other videos" 'yes The title' <<C &
<div class=row><div style="flex:1"><p>yes The title</p><input id=f class=field></div><div class=list><p>no Watch next</p></div></div>
C
site "form with labels beside the fields" 'yes Why do you apply?' <<C &
<div style="display:flex"><label style="width:300px">yes Why do you apply?</label><textarea id=f style="width:500px;height:200px"></textarea></div>
C
site "field in a component" 'yes the post' <<C &
<div class=row><div class=list>$chats</div><div class=main><p>yes the post</p><div id=host></div></div></div>
<script>document.querySelector("#host").attachShadow({ mode:"open" }).innerHTML = "<textarea id=f></textarea>"</script>
C
site "lines and links" 'yes g2a.com|eneba.com|so it is unbroken' <<C &
<p>yes <a href=#>g2a.com</a><br><a href=#>eneba.com</a></p><p>so it is <b>un</b>broken</p><textarea id=f></textarea>
C
site "password" 'no field' <<< '<p>no Your bank</p><input type=password id=f>' &
wait
cat "$work"/*.result
[ "$(cat "$work"/*.result | grep -c ^ok)" = "$(grep -c '^site "' tests/sites.sh)" ]
