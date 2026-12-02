"""Sends what Cura's OctoPrint plugin sends, through Qt, for POP's tests of
the slicer endpoint (#37).

    python3 cura_qt.py BASE_URL KEY GCODE FILENAME

The plugin is fieldOfView's OctoPrint Connection at v3.7.3, in Cura 5.14.0.
It runs only inside Cura, so this makes the Qt calls its code makes, in the
order it makes them:

1. GET api/settings: the add-printer dialog's key check
   (DiscoverOctoPrintAction.py).
2. GET api/printer, then GET api/job: what the device polls
   (OctoPrintOutputDevice.py, _polling_end_points).
3. POST api/files/local: the upload as _sendPrintJob builds it after
   "Queue job" (_forced_queue): a `path` part, then the file. With the
   printer offline it adds no `select` or `print`.
4. POST to the upload's Location, {"command": "select"}: _selectAndPrint,
   with the end point cut from the Location after "api/".

Each request carries what _createEmptyRequest sets: X-Api-Key, the plugin's
User-Agent, and Content-Type application/json, except the upload, which
postFormWithParts (Cura's NetworkedPrinterOutputDevice.py) leaves to Qt.
The parts are _createFormPart's.
"""
import sys

from PyQt6.QtCore import QCoreApplication, QUrl
from PyQt6.QtNetwork import (
    QHttpMultiPart,
    QHttpPart,
    QNetworkAccessManager,
    QNetworkRequest,
)

base, key, gcode, filename = sys.argv[1:5]
api = base.rstrip("/") + "/api/"
# CuraApplication's name and version, then the plugin's (its __init__).
UA = "cura/5.14.0 OctoPrintPlugin/3.7.3"
H = QNetworkRequest.KnownHeaders

app = QCoreApplication([])
nam = QNetworkAccessManager()


def request(target, content_type="application/json"):
    r = QNetworkRequest(QUrl(api + target))
    r.setRawHeader(b"X-Api-Key", key.encode())
    r.setRawHeader(b"User-Agent", UA.encode())
    if content_type is not None:
        r.setHeader(H.ContentTypeHeader, content_type)
    return r


def form_part(content_header, data, content_type=None):
    p = QHttpPart()
    if not content_header.startswith("form-data;"):
        content_header = "form-data; " + content_header
    p.setHeader(H.ContentDispositionHeader, content_header)
    if content_type is not None:
        p.setHeader(H.ContentTypeHeader, content_type)
    p.setBody(data)
    return p


def wait(reply):
    loop = []
    reply.finished.connect(lambda: (loop.append(1), app.quit()))
    if not loop:
        app.exec()
    code = reply.attribute(QNetworkRequest.Attribute.HttpStatusCodeAttribute)
    print(reply.url().toString(), code, file=sys.stderr)
    return reply


for target in ["settings", "printer", "job"]:
    wait(nam.get(request(target)))

body = open(gcode, "rb").read()
multi = QHttpMultiPart(QHttpMultiPart.ContentType.FormDataType)
# job_name has no folder, so dirname is empty.
multi.append(form_part('name="path"', b"", "text/plain"))
multi.append(
    form_part('name="file"; filename="%s"' % filename, body, "application/octet-stream")
)
up = wait(nam.post(request("files/local", content_type=None), multi))
location = up.header(H.LocationHeader).toString()
end_point = location.split("api/", 1)[1]
wait(nam.post(request(end_point), b'{"command": "select"}'))
