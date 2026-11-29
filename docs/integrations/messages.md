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

Until a member chooses, CS:S delivers only high-urgency messages.

**When CS:S can't take one.** POP keeps each message until CS:S has it. If
CS:S is unreachable, busy, or over its limit, POP tries again after 30
seconds, then twice as long each time, up to an hour, and logs each failure
as a warning. After 8 tries, or at once if CS:S refuses the message for what
it is, POP gives up and logs an error. A message carries a key, so one CS:S
took but whose answer was lost is never delivered twice. A member who has
never signed in with CS:S can't be named to it, and gets none.

## Without CS:S

With no provider set, POP sends no personal messages. Email from POP itself,
and web push to POP's phone app, are later work.
