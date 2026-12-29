#!/usr/bin/env python3
"""Stands in for an AI, so that tests can slow it down, break it and read what
it was asked.

    fake_ai.py --port PORT ...

It can stand in for llama-server, which the daemon starts, and for a service
with OpenAI's API.
$FAKE_AI is a folder: every request is added to `asked`, `delay` holds seconds
to wait, and while `down` exists every answer is an error."""
import json, os, pathlib, re, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

folder = pathlib.Path(os.environ["FAKE_AI"])
HINT = " and more words"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, body, kind="application/json", status=200):
        try:
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass  # the user typed on, so the daemon hung up

    def do_GET(self):
        self.reply(b"{}")

    def do_POST(self):
        asked = self.rfile.read(int(self.headers["Content-Length"])).decode()
        question = json.loads(asked)
        if self.path == "/tokenize":
            return self.reply(b'{"tokens": [1, 2, 3]}')
        if question.get("prompt", "").startswith("word word"):
            return self.reply(b"{}")  # the daemon warms up
        with open(folder / "asked", "a", encoding="utf-8") as log:
            log.write(json.dumps(question, ensure_ascii=False) + "\n")
        if (folder / "delay").exists():
            time.sleep(float((folder / "delay").read_text()))
        if (folder / "down").exists():
            return self.reply(b'{"error": "out of order"}', status=500)
        if self.path.endswith("/chat/completions"):
            answer = {"choices": [{"delta": {"content": HINT}, "finish_reason": "stop"}]}
        else:
            # A grammar holds the answer to the word being typed.
            typed = re.match(r'root ::= "(.*)" \[', question.get("grammar", ""))
            answer = {"content": typed[1] if typed else HINT, "stop": True, "stop_type": "eos"}
        self.reply(f"data: {json.dumps(answer)}\n\n".encode(), "text/event-stream")


port = int(sys.argv[sys.argv.index("--port") + 1])
ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
