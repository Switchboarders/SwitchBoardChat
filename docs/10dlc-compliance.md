**English** · [Français](fr/10dlc-compliance.md)

# SMS registration (10DLC / TCR): guide for operators and AI assistants

This page is written so that an operator, or an AI assistant helping one, can get a call center's SMS registered
through voip.ms's 10DLC process and write texts that pass vetting. It describes what SwitchBoardChat (and its sibling
SwitchBoard, which sends the volunteer reminders) sends today, what the carriers' registry requires, where the two
differ, and ready-to-adapt wording.

*Snapshot of 2026-12-14. Rules, fees and form fields change: if the operator's voip.ms ticket or checklist says
something different, the ticket wins. This page is not legal advice.*

## 0. If you are an AI assistant reading this

1. **Do not invent identifiers.** Legal name, enterprise numbers (NEQ, BN, DUNS), addresses, phone numbers, DIDs and
   the brand name come from the operator. Ask; never fill a gap with a plausible value.
2. **Draft, do not submit.** Prepare answers and texts for the operator to review and send in their own voip.ms ticket.
3. **Ask first** (one short message): which flows apply (callers, volunteers, both); the name to show in the texts
   (legal name or a display name: some organizations want discretion); the DIDs involved; whether the website has a
   privacy policy and terms page; where volunteers consent to reminders; expected volume; which macros (welcome,
   no respondent, help) each call center has set.
4. **Say what is verified and what is not.** Section 9 lists the open points.
5. **Respect confidentiality.** Never ask the operator to paste real conversations or caller numbers (Law 25: see
   [law25.md](law25.md)).
6. **Answer in the operator's language.** Texts to callers stay bilingual, as the software sends them today.
7. **Suggest a legal review** of consent texts and notices, in French first (as [law25.md](law25.md) already says).

## 1. How the process works with voip.ms

Business texts (A2P) sent from a 10-digit number must be registered with The Campaign Registry (TCR). voip.ms does
the paperwork through its support ticket. Two steps, in order:

| Step | What you send | Cost (pass-through, as of the ticket) |
|---|---|---|
| 1. **Brand** | The "Creation of your Brand with TCR" form: who the organization is | 4.50 USD, once |
| 2. **Campaign** | A second form: what the messages are and how people opt in, plus the DIDs to attach | 15 USD once, plus a monthly fee by campaign type |

Campaign vetting then takes up to 15 days (voip.ms wiki). Facts to keep in mind:

- **DIDs**: digits only, separated by a comma and a space; local US or Canadian numbers only, no toll-free. The wiki
  gives a maximum of 43 DIDs per campaign; the checklist says number pooling must be "Yes" above 49 numbers.
- **Monthly fee by type** (voip.ms wiki): Low Volume Mixed 1.50 USD, Charity 3.00, Emergency 5.00, most other types
  10.00, Agents and Franchises 30.00. The wiki's introduction says "2.00 to 30.00", which does not match its own table:
  confirm with support.
- **Message rates** (voip.ms pricing page, Dec 2026): SMS from 0.0075 USD, MMS from 0.02, numbers from 1.10 USD a month,
  for the US and Canada. Per-message carrier fees are absorbed by voip.ms since February 2023. Registration does not
  change these rates, but ask support to confirm.
- **Wrong information** can get messages blocked and may lead to fines (voip.ms ticket).

## 2. What the software sends today

Caller flow (SwitchBoardChat, `src/deny_list.rs`, `src/macros.rs`, `src/auto_sms.rs`): the caller texts the call
center's number first, so the opt-in is consumer-initiated. Keywords are matched on the whole message, ignoring case,
accents and punctuation.

| Message | When | Text today |
|---|---|---|
| First-contact notice | Once per caller, appended to the first automatic SMS (or alone) | `Private. Your texts are deleted after {days} days. Reply STOP to opt out, HELP for help. / Privé. Vos textos sont supprimés après {days} jours. Répondez ARRET pour vous désabonner, AIDE pour de l'aide.` (longer than one SMS: split) |
| Welcome, "no respondent" | Automatic macros | Set by each call center; not defined in code |
| STOP confirmation | Caller texts STOP, STOPALL, END, CANCEL, UNSUBSCRIBE, QUIT, REVOKE, OPTOUT, ARRET, ARRETER | `You're unsubscribed, no more messages. Reply START to resume. / Vous êtes désabonné, plus aucun message. Répondez REPRENDRE pour revenir.` |
| START confirmation | Caller texts START, UNSTOP, REPRENDRE | `You're subscribed again. Reply STOP to stop. / Vous êtes réabonné. Répondez ARRET pour arrêter.` |
| Respondent `!stop` | A respondent opts the caller out | `As requested, you're unsubscribed. Reply START to resume. / À votre demande, vous êtes désabonné. Répondez REPRENDRE pour revenir.` |
| HELP reply | Caller texts HELP, AIDE or INFO (always answered, even after STOP) | The call center's macro tagged `help`, otherwise `Our support team's text line. Reply STOP to opt out, START to resume. / Ligne texto de notre équipe. ARRET pour vous désabonner, REPRENDRE pour revenir.` |
| Respondent replies | A volunteer answers in the Matrix room | Free text, relayed as is |

Behaviors worth knowing: opted-out callers receive nothing except HELP and one confirmation; the opt-out list is kept
(as a keyed hash) so it is honored later; texts are deleted after `SMS_IDLE_RETENTION_DAYS` (default 7); automatic
texts are rate-limited per caller. voip.ms refuses an SMS over 160 characters, so automatic texts must fit in one SMS
(a test checks it) or be split by the sender.

Volunteer flow (SwitchBoard, `modules/telephonie/RappelsSms.php`, a separate repository): shift reminders from the
on-call calendar, French source strings (gettext translations may exist):
`{name} vous êtes cédulé demain le {DD} : {slots}` and `{name} vous êtes cédulé dans la prochaine heure de {slots}`.

**A volunteer's STOP does not stop the reminders** (checked in the code on 2026-12-14). SwitchBoard keeps no opt-out
list and does not read SwitchBoardChat's. A volunteer who answers STOP on a number connected to SwitchBoardChat gets
the "no more messages" confirmation, and the reminders keep coming. Until this is fixed, do not add opt-out wording to
the reminders; to stop them, a coordinator removes the `*` and `!` marks from that person's calendar entries.

## 3. Requirements and gaps

From the voip.ms 10DLC Vetting Checklist (Dec 2026). "Partial" and "Gap" need action before submitting.

| Requirement | Status | Action |
|---|---|---|
| Opt-in message with brand name, message frequency, "Message and data rates may apply", HELP and STOP | **Partial**: has STOP, HELP and retention; no brand name, frequency or rates | Rewrite the first-contact notice (section 4) |
| Opt-out keywords, and a confirmation with the brand name saying no further messages will come | **Partial**: keywords and confirmation exist; no brand name | Add the brand name |
| HELP keywords, and a reply with brand name and a phone, email or website | **Gap** by default | Set a `help` macro in every call center (section 4) |
| Reminders to volunteers identify the brand and tell how to opt out | **Gap** | Make STOP really stop the reminders (section 2), then add brand name and STOP wording |
| Sample messages: brand name in each, at least one with opt-out wording, one per use case if mixed | To prepare | Section 5 |
| Call to action / message flow describing every opt-in method, with proof | To prepare | Section 5 |
| Website, with a privacy policy and terms pages linked in the form | Operator's site | Section 6 |
| Brand support email on the same domain as the website | Operator | Use an address at the site's domain |
| Description matches the registered use case; every use case is described | To prepare | Section 5 |

## 4. Wording to adapt

In each call center, create macros tagged (or named) `sms_brand` and `sms_help_contact` (or set `SMS_BRAND` and `SMS_HELP_CONTACT`, shared by all call centers) to have the app send the texts below (except the welcome and "no respondent" macros, and a `help` macro, which replaces the default reply).

Replace `{BRAND}` with the name approved for display and `{PHONE}` with the call center's help number. Lengths
are for a 19-character brand name and `{days}` = 7. In the bilingual texts below, characters such as ê, î, ô or ç are
outside the basic SMS alphabet, which on some routes lowers the per-segment limit (general SMS behavior, not confirmed
by voip.ms): keep texts short.

| Text | Wording | Length |
|---|---|---|
| First-contact notice (opt-in message) | `{BRAND}: texts are private, deleted after {days} days. Msg frequency varies. Msg & data rates may apply. HELP for help, STOP to opt out. / Textos privés, supprimés après {days} jours. Fréquence variable. Frais possibles. AIDE pour de l'aide, ARRET pour vous désabonner.` | 271 (2 SMS) |
| STOP confirmation | `{BRAND}: unsubscribed, no more messages. START to resume. / Désabonné, plus aucun message. REPRENDRE pour revenir.` | 126 |
| START confirmation | `{BRAND}: subscribed again. Msg & data rates may apply. STOP to stop. / Réabonné. ARRET pour arrêter.` | 112 |
| Respondent `!stop` | `{BRAND}: as requested, you're unsubscribed. START to resume. / À votre demande, désabonné. REPRENDRE pour revenir.` | 126 |
| HELP reply (the `help` macro) | `{BRAND}: for help call {PHONE}. Msg & data rates may apply. STOP to opt out. / Aide : {PHONE}. ARRET pour vous désabonner.` | 144 |
| Welcome macro | Start with `{BRAND}:` so the first message names the sender | |
| Volunteer reminder (not before STOP is honored, section 2) | `{BRAND}: {name}, vous êtes cédulé demain le {DD} : {slots}. ARRET = plus de rappels / STOP = no more reminders` | about 125 |

## 5. Campaign form: answers to prepare

**Use case.** The messages mix notifications to volunteers and conversational replies to people who text first, so the
candidates are Low Volume Mixed (1.50 USD a month), Charity (3.00) or Mixed (10.00). Low Volume Mixed is meant for small
volumes and carries lower delivery limits (to confirm with voip.ms); if volume may grow a lot, ask support which type
avoids re-registering later. Whether a Canadian non-profit qualifies for Charity is not confirmed.

**Description** (adapt; every use case must be named; say so if donations are collected, normally none):

> {BRAND} operates a volunteer help line. This campaign covers two uses: (1) conversational text replies from help-line
> volunteers to people who text our number first, and (2) schedule reminders sent to the volunteers on call. Messages
> are never promotional and no mobile opt-in data is shared with third parties.

**Call to action / message flow**, one paragraph per opt-in method:

> *Callers:* the person texts our published help-line number on their own initiative. Our number is published on
> {URL} and in {directories}. Our first reply states the brand name, that message frequency varies, that message and
> data rates may apply, how to get help (HELP) and how to opt out (STOP), and links to our privacy policy and terms.
> *Volunteers:* volunteers give their number when they join the on-call schedule and agree in writing (volunteer
> agreement, clause "{clause}") to receive reminders; each reminder tells them how to opt out.

Attach the proof (screenshot of the page that publishes the number, the volunteer agreement clause). Reviewers check
the disclosure the person actually sees at opt-in.

**Sample messages**: the same wording as section 4 (the real texts), each naming the brand, at least one with
opt-out wording, one per use case. Samples must match what is really sent.

**Attributes.** Embedded link: "No" unless a text contains a URL (then "Yes", and a sample must contain it; simplest
is to avoid URLs in SMS). Embedded phone number: "No" (the contact given in the HELP reply is excluded). Age-gated
content: "No". Direct lending: "No". Number pooling: "No" unless the campaign needs more than 49 numbers. Terms and
Conditions: "Yes", with the link.

## 6. Website pages

- **Privacy policy** (linked in the form): must say that no mobile opt-in or consent data is shared with third parties
  for marketing. Also cover Law 25 (see [law25.md](law25.md) and the wp-chat template).
- **Terms and conditions**, with an SMS section listing: the types of messages (conversations with the help line,
  volunteer reminders), the cadence, the message and data rates notice, the privacy policy link, HELP and the
  opt-out instructions (STOP).

## 7. Brand form notes for a Canadian non-profit

- Vertical: "Non-Profit Organization"; legal form: "Charity / non-profit organization"; country: Canada;
  relationship with TCR: Basic Account for a first registration.
- The legal name, address and website must match each other and the voip.ms account holder; the support email should
  be on the website's domain.
- Stock symbol and exchange: only for public companies. EIN: US only.
- **BN**: the form says that for Canada you must provide the Business Number. That is the federal 9-digit number from
  the CRA, **not** the Quebec enterprise number (NEQ). Registering in Quebec does not by itself assign a BN; one is
  assigned when the organization registers with the CRA (for example payroll) or incorporates federally. Ways to find
  an existing BN: CRA letters, the CRA business account, the accountant or the CRA business enquiries line. If there
  is none, ask voip.ms whether the NEQ is acceptable, or register for a BN online with the CRA.
- **DUNS**: free from Dun & Bradstreet, normally up to 30 business days (a paid expedited option exists). Ask voip.ms
  whether it is required when the BN or NEQ is provided.

## 8. Frequent causes of rejection

A description that does not match the registered use case; no brand name in the opt-in, HELP or sample messages; no
opt-out wording in any sample; a website that is missing or does not match the brand; no proof of opt-in; privacy
policy or terms pages that lack the SMS clauses above; samples that differ from the texts really sent.

## 9. Open points (not verified when this page was written)

- Whether 10DLC registration applies to traffic that stays between Canadian numbers (the voip.ms wiki does not say).
- Delivery limits of Low Volume Mixed, and whether Charity is open to a Canadian non-profit.
- Whether voip.ms accepts the NEQ in place of a BN or a DUNS.
- Whether each number's voip.ms SMS callback points at SwitchBoardChat (without it, a volunteer's STOP is not even
  seen; see section 2).
- The exact text of each call center's welcome, "no respondent" and `help` macros.
- Law 25, Canadian anti-spam rules and language requirements are separate from carrier registration: ask a lawyer.

## 10. Sources

- voip.ms wiki, [10DLC Business Text Messaging Regulations and Requirements](https://wiki.voip.ms/article/10DLC_Business_Text_Messaging_Regulations_and_Requirements)
- voip.ms [messaging pricing](https://voip.ms/products/messaging-suite)
- voip.ms support ticket, "10DLC Vetting Checklist" and "Creation of your Brand with TCR" forms (provided to the
  operator by voip.ms, Dec 2026; summarized here)
- CRA, [ways to find an existing business number](https://www.canada.ca/en/revenue-agency/services/tax/businesses/topics/business-registration/find-business-number.html)
- Dun & Bradstreet, [get a D-U-N-S number](https://www.dnb.com/duns-number/get-a-duns.html)
