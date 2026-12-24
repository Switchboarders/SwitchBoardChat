"""Texting through Twilio, SignalWire, Telnyx and Plivo, end to end: signed webhook in, Matrix room, respondent's reply
captured by a fake of the provider's API (fakesms.py). Their real APIs are not tried here."""
import base64
import hashlib
import hmac
import json
import time
import urllib.error
import urllib.parse
import urllib.request

import lib
from lib import BRIDGE, COMPOSE, ROOT, SERVER, WORK, Visitor, compose, in_synapse_image, sh

FAKE = WORK / "fakesms"
OVERRIDE = COMPOSE + ["-f", str(ROOT / "sms.override.yml")]
DID, CALLER = "5145550177", "4385550199"
ADMIN_TOKEN = "e2e-admin-token"
HOSTS = {"twilio": "api.twilio.com", "signalwire": "banc.signalwire.com", "telnyx": "api.telnyx.com", "plivo": "api.plivo.com"}
ACCOUNTS = {
    "twilio": {"provider_account": "AC0e2e", "provider_secret": "twilio-token", "provider_space": "", "provider_verification_key": ""},
    "signalwire": {"provider_account": "project-e2e", "provider_secret": "PTsignalwire", "provider_space": "banc.signalwire.com",
                   "provider_verification_key": "PSKsignalwire"},
    "telnyx": {"provider_account": "", "provider_secret": "KEYtelnyx", "provider_space": "", "provider_verification_key": ""},
    "plivo": {"provider_account": "MAe2e", "provider_secret": "plivo-token", "provider_space": "", "provider_verification_key": ""},
}


def openssl(*args):
    return sh(["openssl", *map(str, args)])


def certificates():
    """A test certificate authority, a certificate for the four API hosts, and Telnyx's Ed25519 key pair."""
    FAKE.mkdir(parents=True, exist_ok=True)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=e2e test CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign",
            "-keyout", FAKE / "ca.key", "-out", FAKE / "ca.pem")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=fake providers", "-keyout", FAKE / "server.key", "-out", FAKE / "server.csr")
    (FAKE / "server.ext").write_text("subjectAltName=" + ",".join("DNS:" + h for h in HOSTS.values())
                                     + "\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nkeyUsage=digitalSignature,keyEncipherment\n")
    openssl("x509", "-req", "-in", FAKE / "server.csr", "-CA", FAKE / "ca.pem", "-CAkey", FAKE / "ca.key", "-CAcreateserial",
            "-days", "2", "-extfile", FAKE / "server.ext", "-out", FAKE / "server.pem")
    (FAKE / "ca.pem").chmod(0o644)
    openssl("genpkey", "-algorithm", "ed25519", "-out", FAKE / "telnyx.key")
    openssl("pkey", "-in", FAKE / "telnyx.key", "-pubout", "-outform", "DER", "-out", FAKE / "telnyx.pub")
    ACCOUNTS["telnyx"]["provider_verification_key"] = base64.b64encode((FAKE / "telnyx.pub").read_bytes()[-32:]).decode()


def sql(script):
    """Runs Python against the bridge's database (its files belong to root)."""
    return in_synapse_image("import sqlite3, json\nc = sqlite3.connect('/w/db/users.db')\n" + script + "\nc.commit()\n",
                            [(WORK / "bridge", "/w")], interpreter="python")


def wait_web(timeout=240):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            Visitor().start().end()
            return True
        except Exception:
            time.sleep(3)
    return False


def api(command, **extra):
    body = json.dumps({"command": command, **extra}).encode()
    req = urllib.request.Request(BRIDGE + "/sbchat_api", data=body, method="POST",
                                 headers={"Authorization": "Bearer " + ADMIN_TOKEN, "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())


def requests_seen():
    try:
        return [json.loads(line) for line in (FAKE / "requests.jsonl").read_text().splitlines()]
    except OSError:
        return []


def text_of(request):
    if "json" in request["type"]:
        body = json.loads(request["body"])
        return body.get("text", "")
    return dict(urllib.parse.parse_qsl(request["body"])).get("Body", "")


def sent_with(needle, status=None):
    return [r for r in requests_seen() if needle in text_of(r) and (status is None or r["status"] == status)]


def wait_sent(needle, timeout=60, status=None):
    deadline = time.time() + timeout
    while time.time() < deadline:
        found = sent_with(needle, status)
        if found:
            return found[0]
        time.sleep(2)
    return None


def post(path, body, headers):
    req = urllib.request.Request(BRIDGE + path, data=body, method="POST", headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code


def b64_hmac(key, text, algorithm):
    return base64.b64encode(hmac.new(key.encode(), text.encode(), algorithm).digest()).decode()


def inbound(provider, token_hash, text, message_id, signature="good"):
    """The webhook each provider would send for a received text, signed its way. Returns the HTTP status."""
    path = f"/sms_api/{provider}?sbchatapikey={token_hash}"
    url = "https://" + BRIDGE.split("//")[1] + path
    account = ACCOUNTS[provider]
    wrong = "x" if signature == "wrong" else ""
    headers = {"Content-Type": "application/x-www-form-urlencoded"}
    if provider in ("twilio", "signalwire"):
        fields = {"To": "+1" + DID, "From": "+1" + CALLER, "Body": text, "MessageSid": message_id}
        body = urllib.parse.urlencode(fields).encode()
        key = account["provider_secret" if provider == "twilio" else "provider_verification_key"] + wrong
        name = "X-Twilio-Signature" if provider == "twilio" else "X-SignalWire-Signature"
        headers[name] = b64_hmac(key, url + "".join(k + v for k, v in sorted(fields.items())), hashlib.sha1)
    elif provider == "plivo":
        body = urllib.parse.urlencode({"To": "1" + DID, "From": "1" + CALLER, "Text": text, "MessageUUID": message_id}).encode()
        headers["X-Plivo-Signature-V2-Nonce"] = "1234567890"
        headers["X-Plivo-Signature-V2"] = b64_hmac(account["provider_secret"] + wrong, url.split("?")[0] + "1234567890", hashlib.sha256)
    else:
        body = json.dumps({"data": {"event_type": "message.received", "payload": {
            "id": message_id, "from": {"phone_number": "+1" + CALLER}, "to": [{"phone_number": "+1" + DID}], "text": text}}}).encode()
        stamp = str(int(time.time()))
        (FAKE / "signed").write_bytes(stamp.encode() + b"|" + body + wrong.encode())
        openssl("pkeyutl", "-sign", "-rawin", "-inkey", FAKE / "telnyx.key", "-in", FAKE / "signed", "-out", FAKE / "signature")
        headers = {"Content-Type": "application/json", "Telnyx-Timestamp": stamp,
                   "Telnyx-Signature-Ed25519": base64.b64encode((FAKE / "signature").read_bytes()).decode()}
    if signature == "none":
        headers = {"Content-Type": headers["Content-Type"]}
    return post(path, body, headers)


def check_request(R, provider, request):
    """The reply reached the right API, with the account's secret and the numbers in E.164."""
    name = provider
    R.check(f"{name}: sent to {HOSTS[provider]}", request["host"] == HOSTS[provider], request["host"])
    account = ACCOUNTS[provider]
    basic = lambda user: "Basic " + base64.b64encode(f"{user}:{account['provider_secret']}".encode()).decode()
    expected = {
        "twilio": ("/2010-04-01/Accounts/AC0e2e/Messages.json", basic("AC0e2e")),
        "signalwire": ("/api/laml/2010-04-01/Accounts/project-e2e/Messages", basic("project-e2e")),
        "telnyx": ("/v2/messages", "Bearer KEYtelnyx"),
        "plivo": ("/v1/Account/MAe2e/Message/", basic("MAe2e")),
    }[provider]
    R.check(f"{name}: right API path and secret", (request["path"], request["authorization"]) == expected, f"{request['path']}")
    if "json" in request["type"]:
        body = json.loads(request["body"])
        numbers = (body.get("from", body.get("src")), body.get("to", body.get("dst")))
    else:
        body = dict(urllib.parse.parse_qsl(request["body"]))
        numbers = (body.get("From"), body.get("To"))
    R.check(f"{name}: from the line to the caller, in E.164", numbers == ("+1" + DID, "+1" + CALLER), str(numbers))


def run(R, STATE):
    R.section("22. Texts through Twilio, SignalWire, Telnyx and Plivo (fake providers)")
    alice = STATE.get("alice")
    if not alice:
        R.check("needs the 'roundtrip' scenario first (Alice)", False)
        return
    certificates()
    # An administrator token: the bridge seals and hashes it when it starts again
    compose("stop", "bridge")
    sql("c.execute('DELETE FROM call_center WHERE id_call_center = 90')\n"
        "c.execute(\"INSERT INTO call_center (id_call_center, sb_chat_api_token, sb_chat_api_token_hashed, voip_ms_username, voip_ms_api_password,"
        " call_center_did, privilege_level) VALUES (90, '%s', 'x', 'admin-e2e', 'x', 5145550900, 101)\")" % ADMIN_TOKEN)
    try:
        sh(OVERRIDE + ["up", "-d", "--no-build", "fakesms", "bridge"])
        if not R.check("bridge restarts with the fake providers", wait_web()):
            return
        scenario(R, alice)
    finally:
        sh(OVERRIDE + ["rm", "-sf", "fakesms"], check=False)
        compose("up", "-d", "--no-build", "bridge")
        R.check("bridge restarts with its usual settings", wait_web())


def scenario(R, alice):
    new = api("add_new_call_center", provider="twilio", voip_ms_username="", voip_ms_api_password="", call_center_did=DID,
              privilege_level=0, renew_api_token=False, **ACCOUNTS["twilio"])
    if not R.check("SwitchBoard creates a call center with a Twilio account", new["querystatus"] == "Success" and new["vec_answer"], str(new)[:300]):
        return
    token = new["vec_answer"][0]
    token_hash = hashlib.sha256(token.encode()).hexdigest()
    row = json.loads(sql("r = c.execute('SELECT id_call_center, fournisseur, voip_ms_username, voip_ms_api_password FROM call_center"
                         " WHERE call_center_did = %s').fetchone()\nprint(json.dumps(r))" % DID).strip().splitlines()[-1])
    center = row[0]
    R.check("the provider is recorded and its secret stored encrypted", row[1:3] == ["twilio", "AC0e2e"] and row[3].startswith("enc:"), str(row[:3]))
    sql("c.execute(\"INSERT INTO respondant (id_call_center, respondant_username, is_active) VALUES (%d, '@alice:%s', 1)\")" % (center, SERVER))
    time.sleep(12)  # the bridge caches the configuration for 10 s

    mark = alice.mark()
    R.check("twilio: a signed incoming text is accepted", inbound("twilio", token_hash, "Allo, texto par Twilio", "SM-in-1") == 200)
    message = alice.wait_message("texto par Twilio", mark, 90)
    if not R.check("twilio: Alice reads the text in a room", message is not None):
        return
    room = message["room"]
    notice = wait_sent("STOP", 60)
    R.check("twilio: the caller gets the opt-out notice through Twilio", notice is not None and notice["host"] == HOSTS["twilio"])
    alice.send(room, "Bonjour, je vous écoute par texto")
    reply = wait_sent("je vous écoute par texto")
    if R.check("twilio: Alice's reply is sent", reply is not None):
        check_request(R, "twilio", reply)

    mark = alice.mark()
    R.check("a wrong signature is refused", inbound("twilio", token_hash, "Faux texto", "SM-bad", "wrong") == 403)
    R.check("a missing signature is refused", inbound("twilio", token_hash, "Faux texto", "SM-bad2", "none") == 403)
    R.check("a wrong key is refused", inbound("twilio", "0" * 64, "Faux texto", "SM-bad3") == 403)
    R.check("another provider's webhook is refused", inbound("plivo", token_hash, "Faux texto", "SM-bad4") == 403)
    voip = urllib.parse.urlencode({"to": DID, "from": CALLER, "message": "Faux texto", "id": "9", "date": "x", "sbchatapikey": token_hash})
    try:
        urllib.request.urlopen(f"{BRIDGE}/voip_api?{voip}", timeout=20)
        status = 200
    except urllib.error.HTTPError as e:
        status = e.code
    R.check("the voip.ms webhook refuses the key of a Twilio call center", status == 403, str(status))
    R.check("none of the refused texts reaches the room", alice.wait_message("Faux texto", mark, 10) is None)

    # A provider failure: the text waits in the queue and is sent later
    (FAKE / "status").write_text("503")
    alice.send(room, "Message pendant une panne")
    R.check("during an outage the provider is tried", wait_sent("pendant une panne", 40, status=503) is not None)
    (FAKE / "status").unlink()
    R.check("after the outage the queued text is sent", wait_sent("pendant une panne", 100, status=201) is not None)
    (FAKE / "status").write_text("400")
    alice.send(room, "Message que Twilio refuse")
    R.check("a refused text reaches the provider once", wait_sent("que Twilio refuse", 40, status=400) is not None)
    (FAKE / "status").unlink()
    time.sleep(45)  # longer than a queue pass
    R.check("a refused text is not tried again", len(sent_with("que Twilio refuse")) == 1, str(len(sent_with("que Twilio refuse"))))
    queue = json.loads(sql("print(json.dumps(c.execute(\"SELECT processing_level, send_message_url FROM to_voipms_queue\").fetchall()))").strip().splitlines()[-1])
    # Earlier scenarios leave their muted texts ("Test mode") in the queue: every address must be sealed all the same
    R.check("the queue holds neither numbers nor text nor secret in clear",
            all(url.startswith("enc:") for level, url in queue) and [level for level, url in queue].count("Provider return error") == 1,
            str([(level, url[:4]) for level, url in queue]))

    # STOP, HELP, START through the provider
    mark = alice.mark()
    R.check("STOP is accepted", inbound("twilio", token_hash, "STOP", "SM-stop") == 200)
    R.check("Alice is told the caller opted out", alice.wait_message("opted out", mark, 60, room) is not None)
    time.sleep(5)
    before = len(requests_seen())
    mark = alice.mark()
    alice.send(room, "Ce texte ne doit pas partir")
    R.check("after STOP the reply is not sent and Alice is told", alice.wait_message("Message not sent", mark, 60, room) is not None
            and not sent_with("ne doit pas partir") and len(requests_seen()) == before)
    count = len(requests_seen())
    R.check("AIDE is accepted", inbound("twilio", token_hash, "AIDE", "SM-aide") == 200)
    deadline = time.time() + 40
    while time.time() < deadline and len(requests_seen()) == count:
        time.sleep(2)
    helped = [text_of(r) for r in requests_seen()[count:]]
    R.check("AIDE gets the help text through Twilio", any("ARRET" in t for t in helped), str(helped)[:200])
    R.check("START is accepted", inbound("twilio", token_hash, "START", "SM-start") == 200)
    R.check("START resubscribes the caller", wait_sent("subscribed again", 60) is not None)

    # The same call center changes provider, as when SwitchBoard saves the account form
    previous = "twilio"
    for provider in ("signalwire", "telnyx", "plivo"):
        changed = api("update_call_center", provider=provider, voip_ms_username="", voip_ms_api_password="", call_center_did=DID,
                      api_token=token, **ACCOUNTS[provider])
        if not R.check(f"{provider}: the call center changes provider", changed["querystatus"] == "Success", str(changed)[:300]):
            continue
        mark = alice.mark()
        R.check(f"{provider}: a signed incoming text is accepted", inbound(provider, token_hash, f"Allo par {provider}", f"in-{provider}") == 200)
        R.check(f"{provider}: Alice reads it in the same room", alice.wait_message(f"Allo par {provider}", mark, 90, room) is not None)
        R.check(f"{provider}: a wrong signature is refused", inbound(provider, token_hash, "Faux texto", "bad", "wrong") == 403)
        R.check(f"{provider}: the previous provider is refused", inbound(previous, token_hash, "Faux texto", "bad-old") == 403)
        alice.send(room, f"Réponse envoyée par {provider}")
        reply = wait_sent(f"envoyée par {provider}")
        if R.check(f"{provider}: Alice's reply is sent", reply is not None):
            check_request(R, provider, reply)
        previous = provider
    logs = lib.bridge_logs()
    R.check("no number, text or secret of these exchanges in the bridge log",
            not any(secret in logs for secret in (CALLER, "je vous écoute par texto", "twilio-token", "KEYtelnyx", "plivo-token", token_hash)))
