# Asking for a color

Black and white PLA are bought by the space. Other colors are bought
together: a member asks for one, others back it, and once it is fully
chipped in, a printer admin orders it.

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

Everyone backing a request is told when it arrives (#85).
