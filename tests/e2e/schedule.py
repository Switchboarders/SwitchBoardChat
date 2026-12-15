"""Scenario "schedule": respondents and an administrator change a CalDAV calendar through `!cedule` links, and
SwitchBoard reads the result. Needs `bringup` first. The calendar is on a throwaway Radicale server."""
import base64
import json
import re
import time
import urllib.parse
import hashlib
import urllib.error
import urllib.request
from datetime import datetime, timedelta, timezone
from zoneinfo import ZoneInfo

from lib import BRIDGE, PASSWORD, SERVER, WORK, Sim, Visitor, bridge_logs, compose, in_synapse_image

TZ = ZoneInfo("America/Toronto")
CALDAV = "http://127.0.0.1:15232"  # as seen from this machine
CALENDAR = "/planner/sbchat/"
ALICE, BOB, CAROL = f"@alice:{SERVER}", f"@bob:{SERVER}", f"@carol:{SERVER}"
LINK = re.compile(r"/cedule#([a-z0-9]+)")


def http(method, url, body=None, headers=None):
    req = urllib.request.Request(url, data=body, method=method, headers=headers or {})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, r.read(), r.headers
    except urllib.error.HTTPError as e:
        return e.code, e.read(), e.headers


def caldav(method, path, body=None, content_type="text/calendar; charset=utf-8"):
    basic = base64.b64encode(f"planner:{PASSWORD}".encode()).decode()
    return http(method, CALDAV + path, body.encode() if body else None,
                {"Authorization": "Basic " + basic, "Content-Type": content_type})


def calendar_text():
    """The whole collection, unfolded"""
    return caldav("GET", CALENDAR)[1].decode().replace("\r\n ", "")


def event(uid, title, start, rule=""):
    stamp = lambda d: d.astimezone(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//e2e//EN", "BEGIN:VEVENT", f"UID:{uid}",
             f"DTSTAMP:{stamp(start)}", f"DTSTART:{stamp(start)}", f"DTEND:{stamp(start + timedelta(hours=3))}",
             f"SUMMARY:{title}"] + ([f"RRULE:{rule}"] if rule else []) + ["END:VEVENT", "END:VCALENDAR", ""]
    status = caldav("PUT", f"{CALENDAR}{uid}.ics", "\r\n".join(lines))[0]
    assert status in (201, 204), f"PUT {uid}: {status}"


def day(offset):
    return (datetime.now(TZ) + timedelta(days=offset)).strftime("%Y-%m-%d")


class Page:
    """What the schedule page does with its link"""

    def __init__(self, token):
        self.token = token

    def call(self, path, body=None):
        headers = {"Authorization": "Bearer " + self.token, "Content-Type": "application/json"}
        status, data, _ = http("POST" if body is not None else "GET", BRIDGE + path,
                               json.dumps(body).encode() if body is not None else None, headers)
        try:
            return status, json.loads(data)
        except ValueError:
            return status, {}

    def state(self):
        return self.call("/cedule/api/state")[1]

    def shifts(self):
        return self.state().get("shifts", [])

    def save(self, date, start, end, **more):
        return self.call("/cedule/api/save", {"line": 2, "date": date, "start": start, "end": end, **more})

    def remove(self, shift_id, scope="one", confirm=False):
        return self.call("/cedule/api/remove", {"line": 2, "id": shift_id, "scope": scope, "confirm": confirm})


def personal_room(sim, timeout=150):
    deadline = time.time() + timeout
    while time.time() < deadline:
        for room in sim.rooms():
            if "Salle Utilisateur" in room["name"] and room["state"] == "Joined":
                return room["room"]
        time.sleep(3)
    raise RuntimeError(f"no personal room for {sim.user}")


def ask(sim, room, text, needle="/cedule#", answer_room=None):
    """Sends a command and returns the bot's answer containing `needle` (None if none comes)"""
    mark = sim.mark()
    sim.send(room, text)
    reply = sim.wait_message(needle, mark, 60, room=answer_room or room)
    return reply["body"] if reply else None


def page_of(body):
    found = LINK.search(body or "")
    assert found, f"no link in {body!r}"
    return Page(found.group(1))


def start_calendar():
    (WORK / "radicale").mkdir(parents=True, exist_ok=True)
    (WORK / "radicale" / "users").write_text(f"planner:{PASSWORD}\n")
    compose("up", "-d", "radicale")
    deadline = time.time() + 60
    while time.time() < deadline:
        try:
            status = caldav("MKCALENDAR", CALENDAR)[0]
            if status in (201, 409, 405):
                return
        except OSError:
            pass
        time.sleep(1)
    raise RuntimeError("the CalDAV server did not come up")


def switchboard(command, **extra):
    """What SwitchBoard sends with the committee's API token"""
    body = json.dumps({"command": command, "api_token": "e2e-token", **extra}).encode()
    status, data, _ = http("POST", BRIDGE + "/sbchat_api", body,
                           {"Authorization": "Bearer e2e-token", "Content-Type": "application/json"})
    answer = json.loads(data)
    return answer["querystatus"] == "Success", answer["message"]


def stored_chats(user):
    """How many conversations the bridge keeps for this person, read straight from its database"""
    script = ("import sqlite3\nc = sqlite3.connect('file:/w/db/users.db?mode=ro', uri=True)\n"
              "print('COUNT=%d' % c.execute('select count(*) from schedule_answer where respondant_username = ?', (" + repr(user) + ",)).fetchone()[0])\n")
    found = re.search(r"COUNT=(\d+)", in_synapse_image(script, [(WORK / "bridge", "/w")], interpreter="python"))
    return int(found.group(1)) if found else -1


def duty(user, on):
    """Puts a respondent of the test call center on or off duty (the earlier steps left only Alice and Carol on)"""
    script = ("import sqlite3\nc = sqlite3.connect('/w/db/users.db')\n"
              "c.execute('UPDATE respondant SET is_active = ? WHERE respondant_username = ?', (%d, %r))\nc.commit()\n" % (on, user))
    in_synapse_image(script, [(WORK / "bridge", "/w")], interpreter="python")


def answer_tracking(R, alice, room, anna, admin_room, bob, bob_room):
    """Law 25 s. 8.1: the administrator offers the counting, each respondent switches it on for themselves"""
    mine = page_of(ask(alice, room, "!cedule"))
    boss = page_of(ask(anna, admin_room, "!cedule @alice"))
    settings = mine.state()["settings"]
    R.check("no answer tracking unless an administrator offers it", mine.state().get("tracking", "absent") is None)
    R.check("and it cannot be switched on then", mine.call("/cedule/api/tracking", {"line": 2, "active": True})[0] == 403)
    mark = alice.mark()
    on = {"line": 2, "mode": settings["mode"], "blocks": settings["blocks"], "tracking": True}
    R.check("the administrator offers answer tracking", boss.call("/cedule/api/settings", on)[0] == 200)
    told = alice.wait_message("Suivi des réponses", mark, 90, room=room)
    R.check("each respondent is told what would be counted and how to turn it on",
            told is not None and "Activer le suivi" in told["body"] and "Turn tracking on" in told["body"], str(told))
    nothing = {"active": False, "required": False, "since": None, "received": 0, "answered": 0, "level": None}
    R.check("the notice says why the counts are wanted", told is not None and "Pourquoi :" in told["body"] and "Why:" in told["body"])
    R.check("and nothing is counted yet", mine.state()["tracking"] == nothing, str(mine.state()["tracking"]))
    R.check("the administrator cannot turn it on for her",
            boss.call("/cedule/api/tracking", {"line": 2, "active": True})[1].get("error") == "not_allowed"
            and boss.state()["tracking"]["active"] is False)
    R.check("she turns it on herself", mine.call("/cedule/api/tracking", {"line": 2, "active": True})[0] == 200)

    def counts(wanted):
        deadline, seen = time.time() + 60, {}
        while time.time() < deadline:
            seen = mine.state()["tracking"]
            if (seen["received"], seen["answered"]) == wanted:
                break
            time.sleep(3)
        return seen

    visitor = Visitor().start()
    visitor.open_stream()
    mark = alice.mark()
    visitor.say("Allo")
    chat_room = alice.wait_room(mark, 90)
    seen = counts((1, 0))
    R.check("a new chat while she is on duty is counted, not yet answered", (seen["received"], seen["answered"]) == (1, 0), str(seen))
    alice.send(chat_room, "Bonjour, je suis là")
    seen = counts((1, 1))
    R.check("her reply counts it as answered, since today, and colours her as answering",
            seen == {"active": True, "required": False, "since": day(0), "received": 1, "answered": 1, "level": "active"}, str(seen))
    # a text reaches the rooms by another road: the same counting, through the webhook voip.ms calls
    mark = alice.mark()
    query = urllib.parse.urlencode({"sbchatapikey": hashlib.sha256(b"e2e-token").hexdigest(), "to": "5145550100",
                                    "from": "4385550142", "message": "Allo par texto", "id": "900001"})
    status = http("GET", f"{BRIDGE}/voip_api?{query}")[0]
    sms_room = alice.wait_room(mark, 90)
    seen = counts((2, 1))
    R.check("a text received while she is on duty is counted too",
            status == 200 and (seen["received"], seen["answered"]) == (2, 1), f"{status} {seen}")
    alice.send(sms_room, "Bonjour, je vous lis")
    seen = counts((2, 2))
    R.check("and her answer to it", (seen["received"], seen["answered"]) == (2, 2), str(seen))

    team = {r["user"]: r["tracking"] for r in boss.call("/cedule/api/team?line=2")[1]["respondents"]}
    R.check("the administrator sees it, and who has not turned it on",
            team[ALICE]["answered"] == 2 and team[CAROL] == nothing, str(team))
    visitor.end()
    mine.call("/cedule/api/tracking", {"line": 2, "active": False})
    R.check("turning it off erases her counts", mine.state()["tracking"] == nothing, str(mine.state()["tracking"]))
    boss.call("/cedule/api/settings", {**on, "tracking": False})
    R.check("once the administrator stops offering it, there is no trace on the page", mine.state()["tracking"] is None)

    # Required: not a choice. It covers those who signed the agreement (which says so), from the day they sign.
    settings_url = "/cedule/api/settings"
    R.check("it cannot be required without being offered",
            boss.call(settings_url, {**on, "tracking": False, "tracking_required": True})[1].get("error") == "invalid_settings")
    mark = alice.mark()
    required = {**on, "tracking": True, "tracking_required": True}
    R.check("the administrator makes it required", boss.call(settings_url, required)[0] == 200)
    told = alice.wait_message("Suivi des réponses", mark, 90, room=room)
    text = told["body"] if told else ""
    R.check("each respondent is told that it is part of the agreement, why, and what starts it",
            all(part in text for part in ("entente de confidentialité", "Pourquoi :", "!signer", "!agreement", "Why:"))
            and "Activer le suivi" not in text and "Turn tracking on" not in text, text[:300])
    covered = {"active": True, "required": True, "since": day(0), "received": 0, "answered": 0, "level": None}
    waiting = {"active": False, "required": True, "since": None, "received": 0, "answered": 0, "level": None}
    team = {r["user"]: r for r in boss.call("/cedule/api/team?line=2")[1]["respondents"]}
    R.check("Alice has signed the agreement: she is counted without having chosen", mine.state()["tracking"] == covered, str(mine.state()["tracking"]))
    R.check("Bob has not: his counting waits for his signature",
            team[BOB]["agreement"]["status"] == "unsigned" and team[BOB]["tracking"] == waiting, str(team[BOB]))
    stopped = mine.call("/cedule/api/tracking", {"line": 2, "active": False})
    R.check("nobody can stop it from the page", stopped[0] == 409 and stopped[1].get("error") == "tracking_required"
            and mine.state()["tracking"]["active"], str(stopped))

    duty(BOB, True)  # on duty but not signed: this is the case that matters
    visitor = Visitor().start()
    visitor.open_stream()
    mark = alice.mark()
    visitor.say("Allo, deuxième appel")
    chat_room = alice.wait_room(mark, 90)
    seen = counts((1, 0))
    R.check("a chat is counted for her", (seen["received"], seen["answered"]) == (1, 0), str(seen))
    alice.send(chat_room, "Bonjour, je suis là aussi")
    seen = counts((1, 1))
    R.check("and her answer", (seen["received"], seen["answered"]) == (1, 1), str(seen))
    R.check("while the bridge keeps nothing for Bob, who has not signed", stored_chats(BOB) == 0 and stored_chats(ALICE) == 1,
            f"{stored_chats(BOB)} {stored_chats(ALICE)}")
    visitor.end()

    ask(bob, bob_room, "!signer Bob Test", needle="Référence")
    team = {r["user"]: r for r in boss.call("/cedule/api/team?line=2")[1]["respondents"]}
    R.check("the day Bob signs, he is counted", team[BOB]["agreement"]["status"] == "signed"
            and team[BOB]["tracking"] == {**covered, "since": day(0)}, str(team[BOB]))
    visitor = Visitor().start()
    visitor.open_stream()
    visitor.say("Allo, troisième appel")
    deadline = time.time() + 60
    while time.time() < deadline and stored_chats(BOB) != 1:
        time.sleep(3)
    R.check("and from then on a new chat is counted for him too", stored_chats(BOB) == 1, str(stored_chats(BOB)))
    visitor.end()

    duty(BOB, False)
    boss.call(settings_url, {**required, "tracking_required": False})
    R.check("when it stops being required, what only the requirement counted is erased",
            stored_chats(ALICE) == 0 and stored_chats(BOB) == 0 and mine.state()["tracking"] == nothing, f"{stored_chats(ALICE)} {stored_chats(BOB)} {mine.state()['tracking']}")
    boss.call(settings_url, {**on, "tracking": False})
    R.check("and with the offer withdrawn too there is no trace", mine.state()["tracking"] is None)


def other_calendar():
    """As another program would export it: a series, a single shift, a meeting, and details that must not come over"""
    at = lambda offset, hour: (datetime.now(TZ) + timedelta(days=offset)).strftime("%Y%m%d") + f"T{hour:02d}0000"
    events = [("imp-1", "@carol", at(5, 9), at(5, 12), "RRULE:FREQ=WEEKLY;COUNT=4"), ("imp-2", "@alice", at(6, 18), at(6, 21), ""),
              ("imp-3", "Souper du comite", at(7, 18), at(7, 20), "")]
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//e2e//EN"]
    for uid, title, start, end, rule in events:
        lines += ["BEGIN:VEVENT", f"UID:{uid}", f"DTSTART;TZID=America/Toronto:{start}", f"DTEND;TZID=America/Toronto:{end}",
                  f"SUMMARY:{title}", "DESCRIPTION:note privee", "LOCATION:chez quelqu un"] + ([rule] if rule else []) + ["END:VEVENT"]
    return "\r\n".join(lines + ["END:VCALENDAR", ""])


def builtin(R, anna, admin_room, alice, room):
    R.section("19. The calendar built into the bridge, as SwitchBoard and an administrator use it")
    compose("exec", "-T", "-u", "sb-chat", "bridge", "/app/switchboard-chat", "schedule-disconnect", "2")
    ok, answer = switchboard("calendar_status")
    R.check("SwitchBoard sees that the line has no calendar", ok and json.loads(answer)["provider"] is None, answer)
    R.check("it switches the built-in one on", switchboard("use_calendar", use=True, name="Ligne integree")[0])
    ok, answer = switchboard("calendar_status")
    status = json.loads(answer)
    R.check("and then finds it", ok and status["provider"] == "built-in" and status["upcoming"] == 0 and status["page_enabled"], answer)
    address = status.get("feed_url") or ""
    R.check("with an address to read it, and no copy noted yet",
            "/cedule/feed/" in address and address.endswith(".ics") and status["imported"] is None, answer)
    R.check("the address stays the same from one look to the next",
            json.loads(switchboard("calendar_status")[1])["feed_url"] == address)
    R.check("and gives the calendar", address != "" and http("GET", address)[0] == 200)
    ok, ics = switchboard("get_calendar")
    R.check("an empty calendar still has the old placeholder event", ok and "DTSTART:20000101T000000Z" in ics, ics[:200])
    ok, answer = switchboard("import_calendar", url="https://127.0.0.1:3443/x.ics")
    R.check("an address inside the server is refused", not ok and answer == "private_address", answer)

    boss = page_of(ask(anna, admin_room, "!cedule"))
    s = boss.state()
    R.check("the administrator's own page offers the team and the import", s.get("admin") is True and s.get("builtin") is True, str(s)[:300])
    status, found = boss.call("/cedule/api/import", {"line": 2, "ics": other_calendar(), "preview": True})
    R.check("a preview counts what would be imported and lists what is left out",
            status == 200 and found["events"] == 2 and found["upcoming"] == 5 and found["skipped"] == [{"title": "Souper du comite", "count": 1}],
            f"{status} {found}")
    R.check("a preview writes nothing", boss.call("/cedule/api/team?line=2")[1].get("shifts") == [])
    status, done = boss.call("/cedule/api/import", {"line": 2, "ics": other_calendar()})
    team = boss.call("/cedule/api/team?line=2")[1]
    R.check("the import fills the team view",
            status == 200 and sorted({x["person"] for x in team["shifts"]}) == [ALICE, CAROL] and len(team["shifts"]) == 5, f"{status} {done} {team}")
    again = boss.call("/cedule/api/import", {"line": 2, "ics": other_calendar()})[1]
    R.check("importing again replaces instead of doubling",
            again.get("replaced") == 2 and len(boss.call("/cedule/api/team?line=2")[1]["shifts"]) == 5, str(again))

    noted = json.loads(switchboard("calendar_status")[1])["imported"]
    R.check("SwitchBoard is told the copy came from a file, and when",
            noted and noted["source"] == "file" and noted["events"] == 2 and noted["at"] > 0, str(noted))

    status, answer = boss.save(day(8), "09:00", "10:00", person="alice", confirm=True)
    R.check("from the team view the administrator adds hours to someone", status == 200, f"{status} {answer}")
    R.check("but not to someone who is not a respondent",
            boss.save(day(8), "11:00", "12:00", person="@personne")[1].get("error") == "not_admitted")
    R.check("and a name nobody has cannot be admitted",
            boss.call("/cedule/api/person", {"line": 2, "person": "@personne", "admitted": True})[1].get("error") == "unknown_person")

    def people():
        team = boss.call("/cedule/api/team?line=2")[1]
        return team.get("people", []), sorted({x["person"] for x in team.get("shifts", [])})

    carol = {"line": 2, "person": "carol", "admitted": False}
    R.check("the administrator removes a respondent", boss.call("/cedule/api/person", carol)[0] == 200)
    listed, on = people()
    R.check("their hours stop counting on the team view", CAROL not in listed and CAROL not in on and ALICE in on, f"{listed} {on}")
    ok, ics = switchboard("get_calendar")
    R.check("and in what SwitchBoard reads", ok and "SUMMARY:@carol" not in ics.replace("\r\n ", ""), ics[:300])
    feed_text = http("GET", address)[1].decode().replace("\r\n ", "")
    R.check("and at the read address", "SUMMARY:@carol" not in feed_text and "SUMMARY:@alice" in feed_text, feed_text[-300:])
    boss.call("/cedule/api/import", {"line": 2, "ics": other_calendar()})
    R.check("an import does not bring them back", CAROL not in people()[0])
    R.check("admitted again, their hours come back",
            boss.call("/cedule/api/person", {**carol, "admitted": True})[0] == 200 and CAROL in people()[1])

    me = page_of(ask(alice, room, "!cedule"))
    mine = me.shifts()
    R.check("the respondent finds her imported and added hours", sorted(x["start"] for x in mine) == ["09:00", "18:00"], str(mine))
    R.check("she cannot see the team", me.call("/cedule/api/team?line=2")[0] == 403)
    ok, answer = switchboard("set_calendar_admins", admins=["alice", "@personne"])
    R.check("SwitchBoard cannot name an account that does not exist",
            not ok and answer == "unknown_account:@personne:" + ALICE.split(":", 1)[1], answer)
    ok, answer = switchboard("set_calendar_admins", admins=["Alice"])
    R.check("it names an administrator of the line", ok and json.loads(answer) == [ALICE]
            and json.loads(switchboard("calendar_status")[1])["admins"] == [ALICE], answer)
    R.check("who then sees the team at once", me.call("/cedule/api/team?line=2")[0] == 200)
    R.check("and stops seeing it once removed",
            switchboard("set_calendar_admins", admins=[])[0] and me.call("/cedule/api/team?line=2")[0] == 403)
    R.check("nor import", me.call("/cedule/api/import", {"line": 2, "ics": other_calendar()})[0] == 403)
    R.check("nor act under another name",
            me.call("/cedule/api/state?line=2&person=carol")[1].get("shifts", []) == []
            and me.save(day(9), "09:00", "10:00", person="@carol")[0] == 403)

    ok, ics = switchboard("get_calendar")
    text = ics.replace("\r\n ", "")
    R.check("SwitchBoard reads the shifts, without the other program's details",
            ok and f"SUMMARY:{ALICE}" in text and "SUMMARY:@carol" in text and "Souper" not in text and "privee" not in text and "quelqu" not in text,
            text[:300])
    (WORK / "schedule-builtin.ics").write_text(ics)

    switchboard("use_calendar", use=False)
    R.check("switched off, the line is no longer offered", me.state().get("lines") == [] and me.save(day(10), "09:00", "10:00")[0] == 403)
    R.check("and SwitchBoard gets an error, not an empty calendar", switchboard("get_calendar") == (False, "calendar_unavailable"))
    switchboard("use_calendar", use=True, name="Ligne integree")
    R.check("switched on again, the hours are still there", len(me.shifts()) == 2)
    R.check("and its read address is the same as before",
            json.loads(switchboard("calendar_status")[1])["feed_url"] == address and http("GET", address)[0] == 200)


def run(R, state):
    R.section("18. Respondents and an administrator edit the calendar themselves (CalDAV)")
    start_calendar()
    # earlier scenarios may have left devices running under these names
    for name in ("alice", "bob", "anna", "dora"):
        if name in state:
            state.pop(name).quit()
    tomorrow_9 = datetime.now(TZ).replace(hour=9, minute=0, second=0, microsecond=0) + timedelta(days=1)
    event("carol-weekly", "@carol", tomorrow_9, "FREQ=WEEKLY;COUNT=10")
    event("note", "Reunion d equipe", tomorrow_9 + timedelta(days=2))

    answers = "\n".join(["3", "http://radicale:5232" + CALENDAR, "planner", PASSWORD, "Ligne E2E", "y", ""])
    out = compose("exec", "-T", "-u", "sb-chat", "bridge", "/app/switchboard-chat", "schedule-connect", "2", input=answers)
    feed = re.search(r"(http://\S+/cedule/feed/\S+\.ics)", out)
    R.check("schedule-connect reads and writes the CalDAV calendar", feed and "Writing works." in out, out[-600:])
    R.check("it names the respondents found", "Reading works" in out and "@carol" in out, out[-600:])
    feed = feed.group(1)

    status, page, headers = http("GET", BRIDGE + "/cedule")
    R.check("the page is served with a strict content policy",
            status == 200 and b"page.js" in page and "default-src 'none'" in headers.get("content-security-policy", ""))
    R.check("its script and style are served",
            all(http("GET", BRIDGE + p)[0] == 200 for p in ("/cedule/page.js", "/cedule/page.css")))
    R.check("the API refuses a made-up link", Page("made-up").call("/cedule/api/state")[0] == 401)

    # In a full run, earlier scenarios leave clients running: several of Alice's would all answer the same
    # verification request, which then never completes. Their sessions stay on the server, unverified or not.
    for key in ("alice", "alice2", "alice3", "fresh", "fresh2", "fresh3", "bob", "carol", "carol3"):
        if key in state:
            state.pop(key).quit()

    alice = Sim("alice", "alice-schedule", cross_sign=True)
    bob = Sim("bob", "bob-schedule")
    state.update(alice=alice, bob=bob)
    # like any respondent who has had a conversation: the bot then knows their devices and gives them a room
    first = Visitor().start()
    mark = alice.mark()
    first.say("Allo")
    R.check("a conversation reaches the respondents", alice.wait_room(mark, 90) is not None)
    room = personal_room(alice)
    body = ask(alice, room, "!cedule")
    R.check("!cedule answers with a link in the personal room", body and "Votre horaire" in body, str(body))
    me = page_of(body)

    s = me.state()
    R.check("the link opens her own schedule on the line",
            s.get("target") == ALICE and s.get("self") is True and s.get("admin") is False and s.get("language") == "fr"
            and s.get("lines") == [{"id": 2, "name": "Ligne E2E"}] and s.get("shifts") == [], str(s))

    status, answer = me.save(day(1), "13:00", "16:00")
    R.check("she adds a shift", status == 200, f"{status} {answer}")
    R.check("it is in the calendar under her name", f"SUMMARY:{ALICE}" in calendar_text())
    R.check("an overlap is refused", me.save(day(1), "14:00", "15:00")[1].get("error") == "overlap")
    R.check("a past shift is refused", me.save(day(-1), "09:00", "10:00")[1].get("error") == "invalid_times")

    status, answer = me.save(day(2), "18:00", "20:00", weekly=True, until=day(23))
    series = [x for x in me.shifts() if x["recurring"]]
    R.check("a weekly shift appears on each date", status == 200 and len(series) == 4, f"{status} {answer} {series}")

    status, answer = me.save(day(2), "19:00", "21:00", replaces={"id": series[0]["id"], "scope": "one"}, confirm=True)
    now = me.shifts()
    R.check("one date of a series can be changed alone",
            status == 200 and sum(x["recurring"] for x in now) == 3
            and any(x["date"] == day(2) and x["start"] == "19:00" and not x["recurring"] for x in now), f"{status} {answer} {now}")

    third = [x for x in now if x["recurring"]][1]
    status, answer = me.save(third["date"], "17:00", "19:00", weekly=True, until=day(23),
                             replaces={"id": third["id"], "scope": "following"}, confirm=True)
    now = me.shifts()
    R.check("a series can be changed from a date on",
            status == 200 and sorted(x["start"] for x in now if x["recurring"]) == ["17:00", "17:00", "18:00"], f"{status} {answer} {now}")

    # Device verification: her own on her page, with nobody else's
    R.check("her page says where her devices stand, not yet verified",
            me.state().get("verification", {}).get("status") in ("unverified", "partial"), str(me.state().get("verification")))
    alice.send(room, "verifier")  # a plain word in her personal room asks for the verification
    deadline, standing = time.time() + 120, {}
    # (she may have other sessions from earlier scenarios, so this one counting as verified is what is checked)
    while time.time() < deadline and not standing.get("unverified", 1) < standing.get("devices", 0):
        time.sleep(4)
        standing = me.state().get("verification") or {}
    R.check("once she has verified, her page counts that session as verified",
            standing.get("status") in ("verified", "partial") and standing["unverified"] < standing["devices"], str(standing))
    R.check("her page says the agreement is not signed", me.state().get("agreement") == {"status": "unsigned", "signed_on": None},
            str(me.state().get("agreement")))
    ask(alice, room, "!signer Alice Test", needle="Référence")
    signed = me.state().get("agreement") or {}
    R.check("once she has signed, it says so, with the day", signed.get("status") == "signed" and signed.get("signed_on") == day(0), str(signed))

    afternoon = next(x for x in now if x["start"] == "13:00")
    status, answer = me.remove(afternoon["id"])
    R.check("removing the only person on asks first", status == 409 and answer.get("error") == "uncovered"
            and answer["periods"][0]["start"] == "13:00", f"{status} {answer}")
    R.check("nothing was removed yet", any(x["start"] == "13:00" for x in me.shifts()))
    R.check("she confirms", me.remove(afternoon["id"], confirm=True)[0] == 200)
    R.check("the shift is gone", not any(x["start"] == "13:00" for x in me.shifts()))

    me.save(day(1), "09:00", "12:00")
    morning = next((x for x in me.shifts() if x["date"] == day(1) and x["start"] == "09:00"), {"id": "?"})
    R.check("no question when someone else covers the time", me.remove(morning["id"])[0] == 200)
    text = calendar_text()
    R.check("others' events are untouched", "SUMMARY:@carol" in text and "COUNT=10" in text and "Reunion d equipe" in text)

    # An administrator who is not a respondent
    anna = Sim("anna", "anna-schedule")
    state["anna"] = anna
    admin_room = personal_room(anna, 200)
    R.check("the bot gives the administrator a room", True)
    boss = page_of(ask(anna, admin_room, "!cedule @carol"))
    s = boss.state()
    R.check("the administrator opens Carol's schedule",
            s.get("target") == CAROL and s.get("self") is False and s.get("admin") is True and len(s.get("shifts", [])) == 10, str(s)[:400])
    carols = s["shifts"][0]["id"]
    R.check("Alice cannot remove Carol's shift", me.remove(carols, confirm=True)[1].get("error") == "unknown_shift")
    everyone = {r["user"]: r["verification"] for r in boss.call("/cedule/api/team?line=2")[1].get("respondents", [])}
    # Carol has signed in nowhere when this scenario runs alone; earlier ones may have given her devices
    R.check("the team lists each respondent's verification, as their own page does",
            everyone.get(ALICE) == me.state()["verification"] and (everyone.get(CAROL) or {}).get("status") in
            ("none", "unverified", "partial", "verified"), str(everyone))
    signatures = {r["user"]: r["agreement"]["status"] for r in boss.call("/cedule/api/team?line=2")[1].get("respondents", [])}
    R.check("and who has signed the agreement",
            signatures.get(ALICE) == "signed" and signatures.get(CAROL) in ("signed", "unsigned"), str(signatures))
    R.check("opening Carol's hours tells the administrator about her shifts, and nobody else",
            (s.get("activity") or {}).get("next") and s["activity"]["idle"] is False and "activity" not in me.state(), str(s.get("activity")))
    settings = {"line": 2, "mode": "blocks", "blocks": [{"label": "Soir", "start": "17:00", "end": "22:00", "days": []}]}
    R.check("Alice cannot change the line's settings", me.call("/cedule/api/settings", settings)[0] == 403)
    R.check("the administrator sets fixed blocks", boss.call("/cedule/api/settings", settings)[0] == 200)
    R.check("a respondent is held to the blocks", me.save(day(3), "09:00", "10:00")[1].get("error") == "not_a_block")
    R.check("a block is accepted", me.save(day(3), "17:00", "22:00")[0] == 200)
    boss.call("/cedule/api/settings", {"line": 2, "mode": "free", "blocks": settings["blocks"]})

    old = me
    for_alice = page_of(ask(anna, admin_room, "!schedule @alice"))
    R.check("!schedule makes an English page", for_alice.state().get("language") == "en")
    R.check("the administrator removes Alice from the respondents",
            for_alice.call("/cedule/api/person", {"line": 2, "admitted": False})[0] == 200
            and for_alice.state().get("admitted") is False)
    R.check("Alice's link no longer works on the line",
            me.save(day(4), "09:00", "10:00")[0] == 403 and me.state().get("lines") == [])
    ok, answer = switchboard("change_respondents", respondent=["@alice", "@carol"])
    R.check("and SwitchBoard cannot put her on duty", "@alice" not in answer and "@carol" in answer, answer)
    for_alice.call("/cedule/api/person", {"line": 2, "admitted": True})
    R.check("and works again once admitted again", me.save(day(4), "09:00", "10:00")[0] == 200)
    ok, answer = switchboard("change_respondents", respondent=["@alice", "@carol"])
    R.check("on duty again too", ok and "@alice" in answer, answer)

    mark = bob.mark()
    bob_room = personal_room(bob)
    refused = ask(bob, bob_room, "!cedule @carol", needle="administrateur")
    R.check("a respondent cannot ask for someone else's link", refused is not None)
    R.check("and gets none", not [e for e in bob.events[mark:] if e["event"] == "message" and "/cedule#" in e["body"]])

    dora = Sim("dora", "dora-schedule")
    state["dora"] = dora
    # Dora is on no line and has never had a conversation: naming her admits her and gives her a room
    admission = ask(anna, admin_room, "!cedule @dora")
    R.check("naming a new person admits them", admission and "fait maintenant partie" in admission, str(admission))
    dora_room = personal_room(dora)
    R.check("someone the administrator asks about gets a personal room", True)
    hers = page_of(ask(dora, dora_room, "!cedule"))
    R.check("the new respondent gets her own link", hers.state().get("lines") == [{"id": 2, "name": "Ligne E2E"}])
    boss = page_of(ask(anna, admin_room, "!cedule @dora"))
    listed = boss.call("/cedule/api/team?line=2")[1].get("respondents", [])
    active = {r["user"]: r["activity"] for r in listed}
    R.check("someone new has not signed the agreement",
            {r["user"]: r["agreement"]["status"] for r in listed}.get(f"@dora:{SERVER}") == "unsigned", str(listed))
    R.check("the team points out who has no shift, and not those who have one planned",
            active.get(f"@dora:{SERVER}") == {"last": None, "next": None, "idle": True} and active.get(ALICE, {}).get("idle") is False,
            str(active))
    boss.call("/cedule/api/person", {"line": 2, "admitted": False})
    R.check("once removed she is told she is not approved",
            ask(dora, dora_room, "!cedule", needle="pas encore partie des répondants") is not None)

    help_text = ask(anna, admin_room, "!aide", needle="Votre guide")
    R.check("!aide gives the administrator the guide", help_text and "/cedule/aide" in help_text, str(help_text))
    help_text = ask(anna, admin_room, "!help", needle="Your guide")
    R.check("!help in English", help_text and "/cedule/help" in help_text, str(help_text))
    theirs = ask(dora, dora_room, "!aide", needle="Commandes")
    R.check("and others are not shown it", theirs and "/cedule/aide" not in theirs, str(theirs))
    for path, word in (("/cedule/aide", "Admettre"), ("/cedule/help", "Admit")):
        status, page, headers = http("GET", BRIDGE + path)
        text = page.decode()
        R.check(f"the guide is served at {path}", status == 200 and word in text and "{{" not in text
                and "default-src 'none'" in headers.get("content-security-policy", ""), str(status))
    R.check("with its style", http("GET", BRIDGE + "/cedule/guide.css")[0] == 200)

    # Typed in a caller's room: the link must only reach the personal room
    visitor = Visitor().start()
    visitor.open_stream()
    mark = alice.mark()
    visitor.say("Allo, est-ce que quelqu un est là?")
    chat_room = alice.wait_room(mark, 90)
    R.check("Alice joins the caller's room", chat_room is not None)
    mark = alice.mark()
    alice.send(chat_room, "!cedule")
    notice = alice.wait_message("salle personnelle", mark, 60, room=chat_room)
    link = alice.wait_message("/cedule#", mark, 60, room=room)
    R.check("in a caller's room she is sent to her personal room", notice is not None and link is not None)
    time.sleep(3)
    R.check("no link in the caller's room", not [e for e in alice.events if e["event"] == "message" and e["room"] == chat_room and "/cedule#" in e["body"]])
    R.check("the caller sees neither the command nor the link", not [t for t in visitor.texts() if "cedule" in t], str(visitor.texts()))
    R.check("the earlier link stopped working", old.call("/cedule/api/state")[0] == 401)
    visitor.end()

    answer_tracking(R, alice, room, anna, admin_room, bob, bob_room)

    status, ics, headers = http("GET", feed)
    text = ics.decode().replace("\r\n ", "")
    R.check("the feed for SwitchBoard lists the shifts",
            status == 200 and text.startswith("BEGIN:VCALENDAR") and f"SUMMARY:{ALICE}" in text and "SUMMARY:@carol" in text
            and "DTSTART:20000101T000000Z" in text and "text/calendar" in headers.get("content-type", ""), f"{status} {text[:300]}")
    # kept to compare with SwitchBoard's own reader: the bridge's feed, and the calendar as the server has it
    (WORK / "schedule-feed.ics").write_bytes(ics)
    (WORK / "schedule-calendar.ics").write_bytes(caldav("GET", CALENDAR)[1])
    R.check("a wrong feed address answers 404", http("GET", BRIDGE + "/cedule/feed/wrong.ics")[0] == 404)
    compose("stop", "radicale")
    status = http("GET", feed)[0]
    R.check("an unreadable calendar is an error, never an empty feed", status == 502, str(status))
    compose("start", "radicale")

    builtin(R, anna, admin_room, alice, room)

    logs = bridge_logs()
    R.check("no link or feed address in the log", "/cedule#" not in logs and me.token not in logs and feed.rsplit("/", 1)[1][:-4] not in logs)
    R.check("no calendar password in the log", "planner:" not in logs)
    for sim in ("anna", "dora"):
        state.pop(sim).quit()
    # for a look at the page afterwards (--keep)
    state["schedule_link"] = ask(alice, room, "!cedule")
    print("    page: " + (state["schedule_link"] or "?"), flush=True)
