#!/usr/bin/env python3
"""Records a real BAM!'s answers to what POP asks about filament (#76-#79),
for the fake BAM! that POP's tests run against.

    BAM_VERSION=v0.20.1 python3 tools/bam/record_filament.py http://127.0.0.1:18091 admin@example.org 'password'

Point it at a fresh, empty BAM! (see
crates/pop-integrations/tests/recordings/README.md). It seeds filament as
docs/integrations/bam.md says to keep it: a consumable category weighed in
grams, with a subcategory per material, each spool an asset whose stock is
its grams. It makes a token the way an admin would for POP (a role holding
assets.read, events.read and stock.record), and records each answer, as POP
asks it, into crates/pop-integrations/tests/recordings/<version>/filament.json.
The tokens' secrets are never written down.
"""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bamrec import Bam

bam = Bam(sys.argv[1], sys.argv[2], sys.argv[3])
call, ok = bam.call, bam.ok
ver = os.environ.get("BAM_VERSION", "v0.20.1")

# ---- what a space has: filament fields, categories, spools ----------------------
def field(key, label, vtype, options=None):
    body = {"key": key, "label": label, "validation_type": vtype}
    if options:
        body["options"] = options
    return ok(*call("POST", "/api/v1/fields", body), f"field {key}")["field"]["id"]

choices = lambda *vs: {"choices": [{"label": l, "value": v} for v, l in vs]}
fields = {
    "material": field("material", "Material", "select", choices(
        ("PLA", "PLA"), ("PETG", "PETG"), ("ABS", "ABS"), ("ASA", "ASA"), ("TPU", "TPU"))),
    "color": field("color", "Color", "text"),
    "brand": field("brand", "Brand", "text"),
    "bought": field("bought", "Bought", "select", choices(
        ("space", "By the space"), ("communal", "Communal"))),
}

def category(name, parent=None, unit="g", threshold=None):
    body = {"name": name, "is_consumable": True, "unit": unit, "is_lendable": False,
            "is_running_low": False, "low_stock_threshold": threshold}
    if parent:
        body["parent_id"] = parent
    return ok(*call("POST", "/api/v1/categories", body), f"category {name}")["category"]["id"]

filament = category("Filament")
pla = category("PLA", filament, threshold=2000)
petg = category("PETG", filament)
# A subcategory's own subcategory: the tree goes deeper than one level.
silk = category("Silk", pla)
for key, fid in fields.items():
    ok(*call("POST", f"/api/v1/categories/{filament}/fields", {"field_id": fid, "is_required": False}),
       f"assigning {key}")

def spool(name, cats, values, grams, threshold=None, unit="g"):
    body = {"name": name, "category_ids": cats, "field_values": values}
    if grams is not None:
        body["stock"] = {"quantity": grams, "unit": unit, "low_stock_threshold": threshold}
    return ok(*call("POST", "/api/v1/assets", body), f"spool {name}")["asset"]["asset"]["id"]

black_1 = spool("PLA Black 1", [pla], {"material": "PLA", "color": "Black", "brand": "Prusament",
                                       "bought": "space"}, 1000, threshold=200)
black_2 = spool("PLA Black 2", [pla], {"material": "PLA", "color": "Black", "brand": "Prusament",
                                       "bought": "space"}, 240, threshold=200)
gold = spool("PLA Silk Gold", [silk], {"material": "PLA", "color": "Gold", "brand": "Eryone",
                                      "bought": "communal"}, 500)
coral = spool("PLA Coral", [pla], {"material": "PLA", "color": "Coral", "brand": "Polymaker",
                                   "bought": "communal"}, 800)
# In the top category rather than a material's, and with no brand or bought.
blue = spool("PETG Blue", [filament], {"material": "PETG", "color": "Navy"}, 1000)
# A spool weighed in another unit, and a thing in the category with no stock:
# neither is filament POP can weigh.
metres = spool("TPU Red", [filament], {"material": "TPU", "color": "Red"}, 50, unit="m")
holder = spool("Spool holder", [filament], {}, None)
empty = spool("PETG White", [petg], {"material": "PETG", "color": "White", "bought": "space"}, 0)
ok(*call("DELETE", f"/api/v1/assets/{empty}"), "archiving the empty PETG White")

# ---- the tokens an admin gives POP ---------------------------------------------
token = bam.token("POP", ["assets.read", "events.read", "stock.record"])
# One made before filament needed stock.record: it reads, but may not weigh.
reader = bam.token("POP reading", ["assets.read", "events.read"])

# Changes after the token exists, so the event history has them.
ok(*call("PUT", f"/api/v1/assets/{blue}", {"field_values": {"material": "PETG", "color": "Blue"}}),
   "editing PETG Blue's color")
ok(*call("POST", f"/api/v1/assets/{coral}/quantity", {"adjust": -120}), "a print using Coral")
ok(*call("POST", f"/api/v1/assets/{black_2}/quantity", {"adjust": -100}), "a print taking Black 2 low")

# ---- what POP asks, as POP asks it ----------------------------------------------
def record(name, method, path, body=None, token=token):
    return bam.record(name, method, path, token, body)

record("categories", "GET", "/api/v1/categories")
record("filament_fields", "GET", f"/api/v1/categories/{filament}/fields")
for name, cat in [("filament", filament), ("pla", pla), ("petg", petg), ("silk", silk)]:
    record(f"{name}_assets", "GET", f"/api/v1/assets?category_id={cat}")
    record(f"{name}_assets_archived", "GET", f"/api/v1/assets?archived=true&category_id={cat}")
record("coral", "GET", f"/api/v1/assets/{coral}")
record("bad_token", "GET", f"/api/v1/assets?category_id={filament}", token="bam_not_a_real_token")
record("no_token", "GET", f"/api/v1/assets?category_id={filament}", token=None)

kinds = ",".join(["asset.created", "asset.edited", "asset.archived", "asset.restored",
                  "asset.quantity_changed", "asset.running_low", "asset.restocked"])
record("events", "GET", f"/api/v1/events?kinds={kinds}&categories={filament}&limit=500")

# Using some (#78), more than there is, and weighing a spool back in (#79).
record("use", "POST", f"/api/v1/assets/{black_1}/quantity", {"adjust": -50})
record("use_too_much", "POST", f"/api/v1/assets/{coral}/quantity", {"adjust": -5000})
record("weigh", "POST", f"/api/v1/assets/{coral}/quantity", {"set": 655})
record("neither", "POST", f"/api/v1/assets/{coral}/quantity", {})
record("not_counted", "POST", f"/api/v1/assets/{holder}/quantity", {"adjust": -1})
record("use_without_permission", "POST", f"/api/v1/assets/{black_1}/quantity", {"adjust": -1},
       token=reader)

# ---- the live WebSocket, as POP's sync opens it ---------------------------------
live_path = f"/api/v1/events/live?kinds={kinds}&categories={filament}"
ws = bam.ws_open(live_path, token)
frames = [bam.ws_text(ws)]  # hello
# Black 1 from 950 to 150, below its threshold of 200. PLA's total falls
# under PLA's threshold too, so Black 2, held off until now by the pool
# (BAM!'s quiet bins), runs low with it.
ok(*call("POST", f"/api/v1/assets/{black_1}/quantity", {"adjust": -800}), "a big print while live")
frames += bam.ws_drain(ws)
# Weighed back in at 900: Black 1 is over its threshold, and PLA's total
# covers Black 2 again, so both are restocked.
ok(*call("POST", f"/api/v1/assets/{black_1}/quantity", {"set": 900}), "a new spool while live")
frames += bam.ws_drain(ws)
ws.close()
bam.recorded["live"] = {"method": "GET", "path": live_path, "status": 101, "body": {"frames": frames}}

ids = {"filament": filament, "pla": pla, "petg": petg, "silk": silk, "gold": gold, "black_1": black_1, "black_2": black_2,
       "coral": coral, "blue": blue, "metres": metres, "holder": holder, "empty": empty}
bam.write(ver, "filament.json", ids, [token, reader])
