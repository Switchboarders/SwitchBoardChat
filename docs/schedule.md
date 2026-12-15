**English** · [Français](fr/schedule.md)

# Respondents edit their own schedule (`!cedule` / `!schedule`)

A respondent asks the bot for a link, opens it on a phone and adds, changes or removes their hours. The hours
are kept in one calendar per committee, and SwitchBoard keeps deciding from it who is on duty. That calendar is
either:

- **built into SwitchBoard Chat** (the simple choice: nothing else to set up, edited on the web page), or
- the committee's own **Google, Outlook or CalDAV** calendar, which coordinators can keep editing as before.

## In Element

| Who | Writes | Gets |
|---|---|---|
| a respondent | `!cedule` (page in French) or `!schedule` (in English) | a link to their own schedule |
| an administrator | `!cedule @name` | admits that person as a respondent if they were not one, and a link to their schedule |

Write it in your personal room with the bot. If you write it in a caller's room, the caller never sees it and
the link is posted in your personal room. A link works for 30 minutes and stops working when you ask for a new one.
Do not forward it: whoever has it can change those hours.

A respondent who has never had a conversation may not have a personal room with the bot yet, and the bot does not
accept invitations. An administrator writing `!cedule @name` creates it and tells them there how to use it.

## Who can be a respondent

Having an account on the Matrix server is not enough: a person has to be **admitted** to the line.

- An administrator writes `!cedule @name`. The account has to exist already (SwitchBoard: *Manage Matrix server
  users*). An administrator of several lines picks the line on the page and taps **Admit as a respondent**.
- Everyone whose events are copied by an import is admitted.
- When a line's calendar is first set up, those it already had are admitted: people SwitchBoard had on duty in the
  past month, and people named in the calendar (for a connected Google, Outlook or CalDAV calendar: past 60 days
  or later).

An administrator removes someone with **Remove from respondents** under *Settings* on that person's page. They lose
access, their hours stop counting (they stay in the calendar and come back if the person is admitted again), and
the bridge no longer puts them on duty, even if a calendar that SwitchBoard reads directly still names them. An
import does not bring them back.

## For administrators

The **administrator's guide** explains the job in plain words. It is served by the bridge at
`<public address>/cedule/help` (French: `/cedule/aide`), `!help` / `!aide` gives its address to administrators, and
SwitchBoard links to it next to the list of administrators.

On the page:

- **Team** shows who is on for the next four weeks, and the days with nobody. Tap a name to edit that person's
  hours, or type a name under *See or add someone’s hours*.
- **Team** → *Respondents* lists the admitted people with the verification of their Element devices: all
  verified, some not, none yet, or no device. Each person also sees their own status at the top of their page,
  with the steps to fix it. Only administrators see other people's. Where the server has a confidentiality
  agreement ([confidentiality-agreement.md](confidentiality-agreement.md)), both places also say whether it is signed
  (and when), or to be signed again.
  It also gives each person's next or last shift, and marks those with none for 60 days and none planned. This is
  worked out from the calendar each time it is shown (the last year of it) and not stored. Shifts say who was down
  to answer, not who did.
- **Answer tracking** (off by default): *Settings* → *Offer respondents to have their answers counted*. The bot
  tells each respondent, and counting starts only for those who switch it on themselves on their page (Law 25,
  s. 8.1; an administrator cannot). The page then shows, over 60 days, how many of the conversations received
  while on duty they wrote in. An administrator can also tick **Required**: it then covers every respondent of the line at once, with nothing for
  them to switch on or sign, and nobody can stop it. The bot does not write to them, so the organisation has to tell
  them (clause 5 of the agreement does, for those who sign it).
  See [law25.md](law25.md) for what is kept.
- **Settings** (bottom of the page): free hours or fixed blocks, removing a respondent, and, for the built-in
  calendar, **Import from another calendar**.

## Import from another calendar

For the built-in calendar. Give the calendar's address (Google's *secret address in iCal format*, Outlook's
published ICS link, any `https://` or `webcal://` iCalendar address) or an `.ics` file (5 MB at most). The page
shows what would be copied before anything is saved.

- Only events titled with a respondent's Matrix name (`@name` or `@name:server`) are copied; the others are
  listed and left out.
- Only names, times and repeats are copied: no descriptions, places, guests or reminders.
- It is a copy, not a link: later changes in the other calendar do not come over. Importing it again replaces the
  events copied before; an event deleted there since stays here until removed on the page.
- An address inside the server's own network is refused. A CalDAV server's address with a password is not
  supported: export an `.ics` file from it instead.

A reverse proxy limits the size of what it lets through (nginx: 1 MB). For larger `.ics` files:

```nginx
location = /cedule/api/import {
    client_max_body_size 11m;
    proxy_pass http://127.0.0.1:8088;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

## Rules

- A respondent only changes events titled with their own Matrix name. A shift ending at or before its start
  ends the next day; 24 hours at most; no two shifts of one person at the same time.
- Removing or changing hours that leaves time with **nobody** on shows that time and asks to confirm.
- A weekly shift can be changed or removed one date at a time, or from a date on. A series that does not repeat
  once a week (every day, several weekdays) can be removed from a date on, but its hours change one date at a time.
- **Who may use a line:** its administrators, and the respondents admitted to it (above). Hours can only be added
  for an admitted respondent. On a new, empty calendar, admit each person with `!cedule @name`, or import the old
  calendar.
- **Free hours or fixed blocks**, per line, set by an administrator at the bottom of the page. With free hours
  (the default) the blocks are shortcuts; with fixed blocks respondents can only pick one of them.
- SwitchBoard picks changes up on its next pass (about 10 minutes).

## Setting it up

### 1. Settings (`.env`)

```sh
SCHEDULE_PUBLIC_URL=https://chat.example.org     # falls back to WEB_PUBLIC_URL
SCHEDULE_ADMINS=@coordinator,@other              # every line
SCHEDULE_ADMINS_3=@someone                       # line 3 only
# SCHEDULE_TIMEZONE=America/Toronto
# SCHEDULE_LINK_MINUTES=30
```

Then recreate the container (`docker compose up -d --force-recreate`). Each administrator gets a personal room
with the bot within a minute or so of the first calendar being set up.

A committee can also name the administrators of its own line in SwitchBoard (next section); they add to those of
`.env`.

The page is served by the bridge at `/cedule`, through the same [reverse proxy](reverse-proxy.md) as the web
chat, over HTTPS only.

### 2. The simple way: tick the box in SwitchBoard

On the committee's *SwitchBoard Chat* page in SwitchBoard, tick **Use the SwitchBoard Chat calendar** and save.
SwitchBoard says whether the bridge already has a calendar for this committee (built-in, Google, Outlook or
CalDAV) and uses it; otherwise a built-in one is created. It can copy the events of the *Calendar URL* used until
then. Unticking it goes back to that URL; the built-in events are kept for next time.

SwitchBoard then asks the bridge for the calendar with the committee's API token, on each pass (about 10
minutes): there is no address to paste. The *Calendar URL* box is hidden meanwhile.

With the box ticked, **Schedule administrators** takes their Matrix names, separated by commas. Every name must
be an account of the bridge's homeserver.

The same page shows where the last copy came from, when, and how many events it brought, and it gives the
**ICS address** of the built-in calendar (read only, secret) for anyone who wants to see it in their own calendar
application. It lists the past week and the next 60 days.

### 3. Or connect a calendar by hand

For a Google, Outlook or CalDAV calendar, or with a SwitchBoard that does not have the box:

```sh
docker compose run --rm sb-chat /app/switchboard-chat schedule-lines        # numbers of the lines
docker compose run --rm sb-chat /app/switchboard-chat schedule-connect 3
```

The command asks for the calendar (choice 4 is the built-in one), reads it, offers to write and remove a test
event, and prints the line's feed address. Events must be titled with the respondent's Matrix name (`@name` or
`@name:server`), as SwitchBoard already expects; other events are left alone.

#### Google

1. In [Google Cloud](https://console.cloud.google.com/), create a project, enable the **Google Calendar API**,
   create a **service account** and download its JSON key.
2. Put the file in the data folder (`./sb-chat/google-service-account.json`) and set
   `GOOGLE_SERVICE_ACCOUNT_FILE=/app/data/google-service-account.json`. It is a password: never commit it.
3. In the calendar's settings, share it with the service account's address with **Make changes to events**.
   A Google Workspace administrator may have to allow sharing outside the organization.
4. Give `schedule-connect` the **Calendar ID** (calendar settings, *Integrate calendar*).

One key serves every Google calendar.

#### Outlook / Microsoft 365

1. In [Microsoft Entra](https://entra.microsoft.com/), register an application. Under *Authentication*, turn
   **Allow public client flows** on. Under *API permissions*, add the delegated Microsoft Graph permissions
   `Calendars.ReadWrite`, `Calendars.ReadWrite.Shared` and `offline_access`.
2. Set `MS_GRAPH_CLIENT_ID` (and `MS_GRAPH_TENANT` for an application limited to one organization).
3. `schedule-connect` shows a code to enter on Microsoft's page. Sign in with the account that owns the
   calendar, or one it is shared with, then choose the calendar.

The sign-in is stored encrypted. It ends if the password changes, if an administrator revokes it or if it stays
unused for about 90 days: run `schedule-connect` again. Some organizations forbid sign-in by code.

#### CalDAV (cPanel, Nextcloud, …)

Give the calendar's own address, with a user and password that can write to it. Examples:
`https://domain:2080/calendars/user@domain/calendar/` (cPanel),
`https://host/remote.php/dav/calendars/user/calendar/` (Nextcloud). The password is stored encrypted.

### Without the box: the feed address

SwitchBoard can also read the calendar from the *Calendar URL* field of the committee's *SwitchBoard Chat* page:
paste the feed address printed by `schedule-connect` (required for CalDAV and the built-in calendar, optional for
Google and Outlook, whose own address may show a change late). The feed lists the past week and the next 60 days.
When the calendar cannot be read it answers an error, so that SwitchBoard keeps its previous copy.

The feed address is a secret and is part of the URL: keep it out of the proxy's access log. With nginx:

```nginx
location /cedule/feed/ {
    access_log off;
    proxy_pass http://127.0.0.1:8088;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

### Other commands

```sh
switchboard-chat schedule-feed <line>        # new feed address; the old one stops working
switchboard-chat schedule-disconnect <line>  # forget the calendar (its events are kept, on the other side or here)
```

## Privacy

The bridge stores, per line: how to reach the calendar (encrypted), a hash of the feed address, the blocks, and
the Matrix names of the admitted and of the removed respondents; and for 30 minutes a hash of each link with who asked for it. With
the built-in calendar it also stores the shifts (name and times) in its database, the feed address itself
(encrypted, to show it again), and the host name, date and size of the last copy; with Google, Outlook or CalDAV
the shifts are only there. See [law25.md](law25.md).
