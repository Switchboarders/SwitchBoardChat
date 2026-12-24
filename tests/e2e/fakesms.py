#!/usr/bin/env python3
"""A fake of the Twilio, SignalWire, Telnyx and Plivo texting APIs, for the "sms_providers" scenario: records each
request in /data/requests.jsonl and answers as their documentation says. /data/status forces an HTTP error."""
import json
import ssl
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

DATA = Path("/data")
ANSWERS = {"api.telnyx.com": (200, {"data": {"id": "telnyx-1"}}), "api.plivo.com": (202, {"message": "message(s) queued", "message_uuid": ["p1"]})}


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode()
        host = self.headers.get("Host", "").split(":")[0]
        code, answer = ANSWERS.get(host, (201, {"sid": "SM1", "status": "queued"}))
        try:
            code, answer = int((DATA / "status").read_text()), {"message": "simulated failure"}
        except (OSError, ValueError):
            pass
        with open(DATA / "requests.jsonl", "a") as log:
            log.write(json.dumps({"host": host, "path": self.path, "authorization": self.headers.get("Authorization", ""),
                                  "type": self.headers.get("Content-Type", ""), "body": body, "status": code}) + "\n")
        data = json.dumps(answer).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(DATA / "server.pem", DATA / "server.key")
server = ThreadingHTTPServer(("0.0.0.0", 443), Handler)
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
