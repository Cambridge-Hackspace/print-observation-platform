# The kiosk box

The tower's own screen (#10): a small Linux box with a touch screen, showing
POP's kiosk page full screen from boot. It is Chromium under
[cage](https://github.com/cage-kiosk/cage), a Wayland compositor that runs one
application and nothing else (ADR 0001, "Kiosk runtime"). The same box can
run POP itself (docs/deployment.md).

## Setting it up

On Debian 12 (bookworm) or later, with POP installed as docs/deployment.md
says, from a checkout of POP:

```sh
sudo packaging/kiosk/setup.sh                       # POP on this box
sudo packaging/kiosk/setup.sh http://pop.local:8080/kiosk   # or elsewhere
sudo reboot
```

It installs cage and Chromium, makes a `kiosk` user that can do nothing but
run the screen (no password, no shell), and starts the screen on boot on the
first virtual terminal (`pop-kiosk@tty1.service`). Running it again puts the
files back as they should be.

What it installs: `/etc/systemd/system/pop-kiosk@.service`
(packaging/kiosk/pop-kiosk@.service), `/etc/pam.d/pop-kiosk`
(packaging/kiosk/pam-pop-kiosk), and `/etc/pop/kiosk.env`, which names the
address the screen opens.

## Making it the kiosk (once)

POP counts the space's network as the space only while an enrolled kiosk
checks in from it (#12). Until this is done, nobody signed out at the space
sees names or cameras, and no member there can control a printer.

1. Plug a keyboard into the kiosk box, and on its screen open POP's admin desk
   (`/admin`). Sign in as an admin.
2. Under **Kiosks**, name it ("The tower") and press **Make this screen a
   kiosk**. That browser, and only it, now holds the kiosk's credential: a
   cookie no page can read, kept by POP only as a hash.
3. Go back to `/kiosk`, sign out of the desk, and unplug the keyboard.

From then on the kiosk checks in every half minute; the desk's **Kiosks**
list shows when and from where it last did, and **Revoke** ends its word at
once. Check it: from a phone on the space's Wi-Fi, signed out, a printer's
camera plays; off the Wi-Fi, it asks you to sign in.

A kiosk vouches for its own network only, and for two minutes after its last
check-in: switch it off, and within two minutes the space's network is like
anywhere else.

## What the screen does

- **Starts on boot** and lands on the tower's home screen.
- **Comes back if the browser crashes or quits:** cage exits when its one
  application does, and the unit starts both again, two seconds later.
- **Never blanks:** cage blanks nothing itself; it only tells other programs
  the screen is idle, and the setup installs none that would act on it.
- **No cursor:** cage shows none while no mouse is plugged in. Plug one in to
  have one.
- **Touch, no keyboard:** taps are clicks. Chromium is in kiosk mode, so
  there is no address bar, no pinch-zoom and no swipe-back to leave the page.

A printer with a camera has a camera button on its card: it opens the camera
full screen, through POP, and the tower comes back after five minutes or a
tap on Back (#58). The space's own network may watch without signing in, so
the kiosk needs no session for it.

**Signing in at the kiosk** (#12): **Sign in**, top right, opens an on-screen
keyboard for a username and password; a card tap will do the same once the
reader is wired (#19). At an enrolled kiosk every sign-in is a kiosk session:
the bar across the top says who, counts down ("Signs you out in 0:45 if the
screen is left alone"), and offers **Tag out**. Touching the screen keeps it
going; left alone, it signs out by itself after `[kiosk] idle_secs` (90
seconds unless set, 15 to 3600), and POP ends it on its side too, so a session
left at the kiosk is over whatever the screen does. An admin signing in at the
kiosk to enrol it, or to fix something, gets the same.

## Looking after it

- See what it is doing: `journalctl -u pop-kiosk@tty1 -f`.
- Restart the screen: `sudo systemctl restart pop-kiosk@tty1`.
- Another address: edit `/etc/pop/kiosk.env`, then restart it.
- A console instead: switch to another terminal (Ctrl+Alt+F2) and sign in as
  an administrator there.

Debian 12 installs cage 0.1.4. What this page says cage does (no blanking,
no cursor without a mouse, `-d`) was read in cage's source at 0.1.4 and at
0.3.1, and holds for both.

## What is not tested

CI installs the packages in the Debian the box runs, checks that the
programs the unit starts are where it says, and has systemd check the unit
(`tools/package-test.sh kiosk`). That the screen comes up on a real panel,
that touch lands where it is tapped, that it never blanks over a day, and
that it comes back after the browser is killed (`sudo pkill chromium`), are
for the tower's own box: check each once when it is set up.

## Clearing a bed

A printer with a print still on its bed shows as done, "still on the bed",
even once the printer itself has gone back to idle (#36). Tap its card to
see whose print it is. Once it is off and the bed is clean, someone signed in
at the kiosk taps **I've cleared the bed**, and the printer is free for the
next print (#47). It is recorded in the audit log.

Who may say so is `[kiosk] bed_cleared_by`: `member` (any member signed in
at the kiosk, the default) or `admin` (only an admin). An admin can also say
so from anywhere, having seen the bed through its camera.


## Waiting in line

A member can join a busy printer's line, at the kiosk or from their phone
(#46). When the printer is free (idle, its bed clear), the first in line has
their turn: the group chat is told, by first name, and the printer is held
for them for `[kiosk] turn_hold_secs` (five minutes unless set, 60 to 3600).
While it is held, no one else can send it a print. They send theirs, or
leave the line, or their time runs out; then the next in line has theirs.

The tower shows whose turn it is and how many wait, named as a print's
owner is: a screen that may not see names sees "Someone's turn".

## Signed in

A member who taps in (or signs in) lands on their own screen (#50, #51):
their prints running now, each with its progress, time left, its camera and
"Something's wrong", which tells the group chat; a print of theirs that is
done goes to its bed, to clear it. "Every printer" shows the tower's list,
and "Back" in the bar returns to their screen. The bar says who, counts down
to signing out, and tags out.


## Starting a print

From their screen, **Start a new print** lists the member's prints waiting
(#52): each with what POP read from it (the printer it was sliced for, time,
filament) and which printers on the tower it was sliced for. **Choose a
printer** shows every printer for it (#53), free printers the checks pass
first, each with its state and, where it can't be used, why:

- **Print here:** sent and started (#45); the member's screen then shows it.
- **Print here?** for one the checks warn about: the warning is shown, and
  **Print here anyway** sends it, which is recorded.
- **Wait for this one** for a busy printer: a place in its line (#46).
- **I've cleared the bed** for a printer with a print still on it (#47).
- **See what happened** for one that needs a hand.
- **Can't print here**, with the reason, for one a check blocks (training,
  say), and **Offline** for one POP can't reach.

## Settings on the desk

The kiosk session's length (`[kiosk] idle_secs`), the line hold
(`turn_hold_secs`) and who may clear a bed (`bed_cleared_by`) can also be set
on the desk's **Settings** (#89): set there, they win over the configuration
file's, at once, and **Use the file's** takes them back to it. Each change is
in the audit log. The same section says what each adapter is (BAM!, go2rtc,
sign-in, cards, training, the group chat, feedback), set where it is set.
