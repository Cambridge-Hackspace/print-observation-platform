# Asking for a color

Black and white PLA are bought by the space. Other colors are bought
together: a member asks for one, others back it, and once it is fully
chipped in, a printer admin orders it.

## At the tower (#57)

The tower's **Filament** screen shows, beside the shelf, what members are
asking for: each color, who backs it, and what is chipped in against its
goal. Requests that have come are left off. Signed in at the tower, a
member backs one ("Me too") or asks for a color on the tower's keyboard;
signed out, the screen says to tap a card first. Where `[throne]
wishlist_url` is set, the space's wishlist is there as a QR code, to open
on a phone and chip in.

## Asking (#81)

On a phone, under the filament on the shelf, **Members are asking for**
lists every request, newest first: the material and color, the note, and
who backs it, by first name. A member signed in can:

- **Ask for a color:** a material (the shelf's first, then PLA, PETG, ABS,
  ASA and TPU), a color, and an optional note. Asking for a material and
  color already asked for, however it is written, backs that request
  instead, so support gathers in one place.
- **Back one** ("Me too"), or stop backing it. The member who asked backs
  their own request for as long as it stands.
- **Withdraw their own,** while no one else backs it. An admin can withdraw
  any request; that is in the audit log.

Anyone at the space sees the requests, and so does any member online, as
they see the shelf. The routes are `GET /api/requests`, `POST
/api/requests` (`{material, color, note}`), `POST` and `DELETE
/api/requests/{id}/support`, and `DELETE /api/requests/{id}`.

## Linking a request to the wishlist (#82)

Money is chipped in through the space's wishlist on Throne. On the desk,
**Requests and the wishlist** links each request to its item there, by the
item's name exactly as Throne has it, and what it costs (the goal): `PUT
/api/admin/requests/{id}/throne`, `{"item": "...", "goal_cents": 2200}`, or
`{"item": null}` to unlink. Each link is in the audit log.

Throne's webhooks name an item and carry no id, so the name is the link,
and an item is one request's. Throne has no way for POP to ask what is on
the wishlist, so POP cannot see an item renamed there: its payments stop
matching, and show to admins as matching no request (#84) until the
request is linked to its new name. A linked request shows on phones as on
the space's wishlist.

## What is chipped in (#83)

Throne tells POP what members chip in, with a webhook. In Throne, turn on
the webhook integration with the subscriber URL
`https://<POP's public address>/api/throne/webhook`, and in POP set
`[throne] webhook = true` (or `POP_THRONE_WEBHOOK=true`). The route is
forwarded in docs/remote/nginx.conf.

POP checks each delivery as Throne's documentation says:

- the Ed25519 signature in `X-Signature-Ed25519`, over
  `X-Signature-Timestamp`, ".", and the raw body, with the key Throne
  publishes (`[throne] public_key` replaces it, should Throne change it);
- the timestamp is within `[throne] tolerance_secs` of now, five minutes by
  default, either way, so an old delivery can't be replayed;
- a delivery that fails either changes nothing, and isn't even recorded.

Each event is recorded first, by its `event_id`, so a repeat is answered
and changes nothing, and then acted on, well within the 10 seconds Throne
waits:

- `contribution_purchased` adds its amount to the request linked to its
  item;
- `gift_crowdfunded` and `gift_purchased` mark it funded, at the whole
  price.

Amounts are in cents.

## Payments that match no request (#84)

An event naming an item no request is linked to is kept, never dropped: a
new item on the wishlist, or one renamed on Throne. On the desk, under the
requests, **Payments that match no request** lists them by item, with how
many, what they came to, and whether Throne said the item was funded
(`GET /api/admin/throne/unmatched`). Choosing an item's request links it
(`POST /api/admin/throne/unmatched/link`, `{"item_name", "request"}`): the
request's link becomes that name, so what comes next matches it, and every
payment already waiting for it is counted, in the order it came, funded as
of when Throne said so. The link is in the audit log. Events that name no
item are listed, and can't be linked.

## From funded to on the shelf (#85)

Once Throne says a request is fully chipped in, a printer admin orders it,
and marks it **Ordered** on the desk (`POST
/api/admin/requests/{id}/ordered`). When it comes:

- **A new spool:** add it to BAM!'s filament first, as any spool is
  (docs/integrations/bam.md#filament), then mark the request **Received**,
  choosing that spool (`POST /api/admin/requests/{id}/received`,
  `{"spool": "<its BAM! id>"}`). Or, where an admin has let POP add
  spools (docs/integrations/bam.md#adding-spools), choose **A new spool,
  added to BAM!** and type its name and grams: POP adds it to BAM! with
  the request's material and color, as `communal` (`{"new": {"name":
  "PLA Teal 1", "grams": 1000, ...}}`), and the request comes as it.
- **More of a spool already there:** choose that spool, and give the
  grams that came (`{"spool": "...", "grams": 1000}`): POP adds them to it
  in BAM!, as a restock. If BAM! won't take them, nothing is marked as
  come.

Everyone backing the request is then told it is on the shelf, as each
chose to hear (`request.arrived`, docs/integrations/messages.md). Ordering
and receiving are in the audit log, and phones show the request as
Ordered, then On the shelf.
