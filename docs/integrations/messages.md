# Personal messages

A personal message goes to one member about their own print (#70): it's
their turn on a printer they waited for, and (with #62) their print is done
or needs a hand. The group chat ([discord.md](discord.md)) is for the whole
space; these are for one person.

## Tell me when it's done

On the phone, each waiting print has a **Tell me when it's done or needs a
hand** switch (#62), shown only where POP sends personal messages. It goes
with the print when it is sent: its owner is sent `print.done` when it
finishes, and `print.needs_hand` the first time it stops for a hand. The
group chat still hears each time a printer needs a hand. The switch is set
while the print waits; once sent, it can't be changed.

## Through CS:S

With `[messages] provider` set to the `[[sign_in.providers]]` that is CS:S,
POP hands each message to CS:S's notification relay. CS:S delivers it
however the member chose under **Profile → Notifications from apps**, and
POP never learns where it went: a message names the member only by the CS:S
id their account was linked to when they first signed in with CS:S. POP
keeps no address, and its answer from CS:S is the same whether the member
receives the message or not.

In CS:S, POP's app needs a client secret and the `notify:members` scope.

```toml
[messages]
provider = "css"
```

At start, POP tells CS:S the kinds of message it sends, so members can
choose per kind:

| Kind | Label members see | Urgency |
|---|---|---|
| `queue.your_turn` | It's your turn on a printer | high |
| `print.done` | Your print is done | normal |
| `print.needs_hand` | Your print needs a hand | high |
| `request.arrived` | A color you asked for is on the shelf | normal |

Until a member chooses, CS:S delivers only high-urgency messages.

**When CS:S can't take one.** POP keeps each message until CS:S has it. If
CS:S is unreachable, busy, or over its limit, POP tries again after 30
seconds, then twice as long each time, up to an hour, and logs each failure
as a warning. After 8 tries, or at once if CS:S refuses the message for what
it is, POP gives up and logs an error. A message carries a key, so one CS:S
took but whose answer was lost is never delivered twice. A member who has
never signed in with CS:S can't be named to it, and gets none.

## By email, without CS:S

Without CS:S, POP can email members itself, through an SMTP server:

```toml
[messages.email]
host = "smtp.example.org"
port = 587
security = "starttls"   # or "tls" (465), or "none" only to this machine
username = "pop"         # the password: POP_MESSAGES_EMAIL_PASSWORD
from = "POP <pop@example.org>"
```

It needs `server.public_url`, for the link each member confirms their
address by. It can't be set beside `[messages] provider`: with CS:S, CS:S
delivers members' messages, and POP keeps no address.

- **A member gives POP their address** on the phone, under **You →
  Messages about your prints**. POP emails a link there, good for a day,
  and sends that address nothing else until they open it, signed in as
  themselves. A member can ask
  for a link once a minute, so POP can't be made to email anyone over and
  over.
- **They choose which kinds** they want, from the table above. Each kind is
  wanted until they say otherwise.
- **They can forget their address** there too. POP then emails them
  nothing more.
- Every email says how to change or stop them.

A message to a member with no confirmed address, or of a kind they don't
want, is given up at once, and logged. An SMTP server that can't take one
right now (a 4xx answer, or no answer) is tried again on the same schedule
as CS:S's relay. One it refuses for good (5xx) is given up and logged.

Neither the address nor the choices go in the audit log: they are each
member's own.

## Alerts on a phone

Wherever POP sends personal messages, through CS:S or by email, a member can
also have each one as an alert on their phone, by web push. It's opt-in per
phone, under **You → Messages about your prints → Alerts on this phone**:
the phone asks them first, and they can turn it off there.

- POP encrypts each alert for that phone (RFC 8291) and signs it as POP
  (VAPID, RFC 8292), so the push service in between can read neither the
  message nor who it's for. POP's signing key is made on first start and
  kept in its database.
- POP posts only to the push services browsers use: Google's (Chrome,
  Android), Mozilla's (Firefox), Apple's (Safari) and Microsoft's (Edge).
  A phone gives POP the address it posts to, so POP refuses any other,
  its own network included.
- It needs `server.public_url` to be `https://`: a browser allows alerts
  only from a page served over HTTPS. On an iPhone, POP must be added to
  the Home Screen first.
- An alert is sent once, as the message is made. One that fails is logged,
  not tried again; a phone whose push service says it has gone is
  forgotten. The message itself still goes through CS:S or by email, with
  their retries.

## Without either

With neither set, POP sends no personal messages, and no alerts.
