#!/usr/bin/env python3
"""Records a real BAM!'s answers to everything POP's BAM! client asks (#20),
for the fake BAM! that POP's tests run against.

    python3 tools/bam/record.py http://127.0.0.1:18090 admin@example.org 'password'

Point it at a fresh, empty BAM! (bam init, migrate, admin create; see
crates/pop-integrations/tests/recordings/README.md). It seeds the printers a
space would have, makes a token the way an admin would for POP (a role holding
only assets.read and events.read), and records each answer, as POP asks it,
into crates/pop-integrations/tests/recordings/<version>/. The token's secret is
never written down.
"""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bamrec import Bam

bam = Bam(sys.argv[1], sys.argv[2], sys.argv[3])
call, ok = bam.call, bam.ok
ver = os.environ.get("BAM_VERSION", "v0.20.0")

# ---- what a space has: printer fields, categories, printers ---------------------
def field(key, label, vtype, options=None):
    body = {"key": key, "label": label, "validation_type": vtype}
    if options:
        body["options"] = options
    return ok(*call("POST", "/api/v1/fields", body), f"field {key}")["field"]["id"]

choices = lambda *vs: {"choices": [{"label": l, "value": v} for v, l in vs]}
fields = {
    "connection": field("connection", "Connection", "select", choices(
        ("moonraker", "Moonraker"), ("octoprint", "OctoPrint"), ("prusalink", "PrusaLink"),
        ("bambu", "Bambu LAN"), ("usb_serial", "USB serial"))),
    "address": field("address", "Address", "text"),
    "camera": field("camera", "Camera", "url"),
    "model": field("model", "Model", "text"),
    "materials": field("materials", "Materials", "text"),
    "training": field("training", "Training", "select", choices(("basic", "Basic"), ("advanced", "Advanced"))),
    "serial": field("serial", "Serial number", "text"),
}
def category(name, parent=None):
    body = {"name": name, "is_consumable": False, "unit": "", "is_lendable": False, "is_running_low": False,
            "low_stock_threshold": None}
    if parent:
        body["parent_id"] = parent
    return ok(*call("POST", "/api/v1/categories", body), f"category {name}")["category"]["id"]

printers = category("Printers")
resin = category("Resin printers", printers)
filament = category("Filament")
for key, fid in fields.items():
    ok(*call("POST", f"/api/v1/categories/{printers}/fields", {"field_id": fid, "is_required": False}),
       f"assigning {key}")

def asset(name, cats, values):
    return ok(*call("POST", "/api/v1/assets", {"name": name, "category_ids": cats, "field_values": values}),
              f"asset {name}")["asset"]["asset"]["id"]

x1 = asset("X1 Carbon", [printers], {"connection": "bambu", "address": "192.168.1.50", "model": "X1C",
                                     "serial": "01S00C123456789", "materials": "PLA, PETG",
                                     "training": "basic", "camera": "rtsps://192.168.1.50/streaming/live/1"})
voron = asset("Voron 2.4", [printers], {"connection": "moonraker", "address": "ws://voron.local:7125/websocket",
                                        "model": "Voron 2.4 R2", "materials": "PLA, PETG, ABS", "training": "advanced"})
mk4 = asset("MK4", [printers], {"connection": "prusalink", "address": "http://192.168.1.52", "model": "Original Prusa MK4"})
incomplete = asset("Ender 3", [printers], {"address": "192.168.1.53"})
old = asset("Old Prusa", [printers], {"connection": "octoprint", "address": "http://192.168.1.54"})
asset("Form 3", [resin], {"model": "Form 3"})
asset("Coral PLA", [filament], {})

# ---- the token an admin gives POP ----------------------------------------------
token = bam.token("POP", ["assets.read", "events.read"])

# Changes after the token exists, so the event history has them.
ok(*call("PUT", f"/api/v1/assets/{voron}", {"field_values": {"connection": "moonraker",
    "address": "ws://voron.local:7125/websocket", "model": "Voron 2.4 R2", "materials": "PLA, PETG, ABS, ASA",
    "training": "advanced"}}), "editing the Voron")
ok(*call("DELETE", f"/api/v1/assets/{old}"), "archiving the old Prusa")

# ---- what POP asks, as POP asks it ----------------------------------------------
def record(name, method, path, token=token):
    bam.record(name, method, path, token)

record("categories", "GET", "/api/v1/categories")
record("printer_fields", "GET", f"/api/v1/categories/{printers}/fields")
record("printers", "GET", f"/api/v1/assets?category_id={printers}")
record("printers_archived", "GET", f"/api/v1/assets?archived=true&category_id={printers}")
record("x1", "GET", f"/api/v1/assets/{x1}")
record("missing_asset", "GET", "/api/v1/assets/00000000-0000-4000-8000-000000000000")
record("bad_token", "GET", f"/api/v1/assets?category_id={printers}", token="bam_not_a_real_token")
record("no_token", "GET", f"/api/v1/assets?category_id={printers}", token=None)
kinds = "asset.created,asset.edited,asset.archived,asset.restored"
record("events", "GET", f"/api/v1/events?kinds={kinds}&categories={printers}&limit=500")
record("live_without_websocket", "GET", f"/api/v1/events/live?kinds={kinds}&categories={printers}")

# ---- the live WebSocket, as POP's sync opens it (#22) ---------------------------
live_path = f"/api/v1/events/live?kinds={kinds}&categories={printers}"
ws = bam.ws_open(live_path, token)
frames = [bam.ws_text(ws)]  # hello
ok(*call("PUT", f"/api/v1/assets/{mk4}", {"field_values": {"connection": "prusalink",
    "address": "http://192.168.1.62", "model": "Original Prusa MK4"}}), "editing the MK4 while live")
frames.append(bam.ws_text(ws))
ok(*call("POST", f"/api/v1/assets/{old}/restore"), "restoring the old Prusa while live")
frames.append(bam.ws_text(ws))
ws.close()
bam.recorded["live"] = {"method": "GET", "path": live_path, "status": 101, "body": {"frames": frames}}

ids = {"printers": printers, "resin": resin, "filament": filament, "x1": x1, "voron": voron, "mk4": mk4,
       "incomplete": incomplete, "old": old}
bam.write(ver, "recordings.json", ids, [token])
