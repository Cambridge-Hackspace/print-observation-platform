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

Chipping in money is through the space's wishlist on Throne (#82, #83), and
everyone backing a request is told when it arrives (#85).
