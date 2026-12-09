#!/usr/bin/env python3
"""Records a real BAM!'s answers to POP adding a spool of filament (#259), for
the fake BAM! that POP's tests run against.

    BAM_VERSION=v0.20.1 python3 tools/bam/record_add_spool.py http://127.0.0.1:18091 admin@example.org 'password'

Point it at a fresh, empty BAM! (see
crates/pop-integrations/tests/recordings/README.md). It seeds filament as
docs/integrations/bam.md says to keep it, puts the filament category in a
scope of its own, and makes POP's token the way an admin would to let POP
add spools: a role holding assets.read, events.read, stock.record, and
assets.write in the filament scope only. Then it records POP adding a spool,
and each way BAM! refuses one, into
crates/pop-integrations/tests/recordings/<version>/add_spool.json. The
tokens' secrets are never written down.
"""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bamrec import Bam

bam = Bam(sys.argv[1], sys.argv[2], sys.argv[3])
call, ok = bam.call, bam.ok
ver = os.environ.get("BAM_VERSION", "v0.20.1")

# ---- what a space has: filament fields, categories, a scope ----------------------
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
    "swatch": field("swatch", "Swatch", "text"),
    "tare": field("tare", "Tare", "number"),
}

def category(name, parent=None, consumable=True):
    body = {"name": name, "is_consumable": consumable, "is_lendable": False, "is_running_low": False}
    if consumable:
        body["unit"] = "g"
    if parent:
        body["parent_id"] = parent
    return ok(*call("POST", "/api/v1/categories", body), f"category {name}")["category"]["id"]

filament = category("Filament")
pla = category("PLA", filament)
# Somewhere POP has no business adding anything.
tools = category("Tools", consumable=False)
# The material is required, so BAM! refuses a spool without one.
for key, fid in fields.items():
    ok(*call("POST", f"/api/v1/categories/{filament}/fields",
             {"field_id": fid, "is_required": key == "material"}), f"assigning {key}")

# The filament in a scope of its own, so POP's write reaches nothing else.
scope = ok(*call("POST", "/api/v1/scopes", {"name": "filament"}), "the scope")["scope"]["id"]
ok(*call("PUT", f"/api/v1/categories/{filament}/scopes", {"scope_ids": [scope]}), "scoping the filament")

# ---- the tokens an admin gives POP ---------------------------------------------
token = bam.token("POP", ["assets.read", "events.read", "stock.record", "filament:assets.write"])
# One made before POP could add spools: it uses them, but may not add one.
user = bam.token("POP using", ["assets.read", "events.read", "stock.record"])

# ---- what POP asks, as POP asks it ----------------------------------------------
def record(name, method, path, body=None, token=token):
    return bam.record(name, method, path, token, body)

def spool(material="PLA", category=pla):
    values = {"color": "Teal", "brand": "Polymaker", "bought": "communal",
              "swatch": "#008080", "tare": "250"}
    if material:
        values["material"] = material
    return {"name": "PLA Teal 1", "category_ids": [category], "field_values": values,
            "stock": {"quantity": 1000, "unit": "g", "low_stock_threshold": None}}

status, added = record("add", "POST", "/api/v1/assets", spool())
if status != 201:
    sys.exit(f"adding the spool: {status} {added}")
teal = added["asset"]["asset"]["id"]
record("add_without_permission", "POST", "/api/v1/assets", spool(), token=user)
record("add_without_material", "POST", "/api/v1/assets", spool(material=None))
record("add_outside_scope", "POST", "/api/v1/assets", spool(category=tools))
# What POP's sync then reads: the new spool in its category, and its creation.
record("pla_assets", "GET", f"/api/v1/assets?category_id={pla}")
kinds = ",".join(["asset.created", "asset.edited", "asset.archived", "asset.restored",
                  "asset.quantity_changed", "asset.running_low", "asset.restocked"])
record("events", "GET", f"/api/v1/events?kinds={kinds}&categories={filament}&limit=500")

ids = {"filament": filament, "pla": pla, "tools": tools, "teal": teal, "scope": scope}
bam.write(ver, "add_spool.json", ids, [token, user])
