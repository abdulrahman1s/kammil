"""How often a model's most likely next word is the one that was written.

    llama-server -m MODEL.gguf --port 8080 --ctx-size 2048 &
    python3 score.py http://localhost:8080 MODEL texts.txt

Lines 1 to 6 of the texts are English, 7 to 9 Arabic, 10 and 11 Egyptian Arabic
and Arabic mixed with English."""
import json, sys, time, unicodedata, urllib.request
url, name = sys.argv[1:3]
def bare(w): return "".join(c for c in w.casefold() if unicodedata.category(c)[0] in "LN")
def ask(text):
    body = json.dumps({"prompt": text, "n_predict": 10, "temperature": 0, "stream": True, "cache_prompt": True}).encode()
    out = ""
    with urllib.request.urlopen(urllib.request.Request(url + "/completion", body, {"Content-Type": "application/json"}), timeout=300) as r:
        for line in r:
            if line.startswith(b"data: {"):
                d = json.loads(line[6:]); out += d.get("content", "")
                if d.get("stop") or len(out.split()) > 1 or (out.strip() and out[-1].isspace()): break
    return (out.split() or [""])[0]
score, start = {}, time.time()
for i, text in enumerate(open(sys.argv[3], encoding="utf-8").read().split("\n")):
    if not text: continue
    kind = "english" if i < 6 else "arabic" if i < 9 else "egyptian+mixed"
    words = text.split()
    for n in range(4, len(words)):
        s = score.setdefault(kind, [0, 0]); s[1] += 1
        s[0] += bare(ask(" ".join(words[:n]))) == bare(words[n])
print("RESULT", name, *(f"{k}: {100*a/b:.1f}% of {b}" for k, (a, b) in score.items()), f"{time.time()-start:.0f}s", sep=" | ")
