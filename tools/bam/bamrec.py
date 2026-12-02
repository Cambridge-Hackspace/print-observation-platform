"""What both BAM! recorders share: talking to a real BAM! over HTTP and its
live WebSocket, and writing what it answered for the fake BAM! to serve.

record.py records the printers (#20, #22); record_filament.py the filament
(#76). Each makes its own seed in a fresh, empty BAM!, so neither depends on
the other having run.
"""
import base64, http.cookiejar, json, os, socket, sys, urllib.error, urllib.parse, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class Bam:
    def __init__(self, base, email, password):
        self.base = base.rstrip("/")
        self.session = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
        self.anon = urllib.request.build_opener()
        self.ok(*self.call("POST", "/api/v1/auth/login", {"email": email, "password": password}), "signing in")
        self.recorded = {}

    def call(self, method, path, body=None, token=None, opener=None):
        req = urllib.request.Request(self.base + path, method=method)
        req.add_header("Accept", "application/json")
        if body is not None:
            req.data = json.dumps(body).encode()
            req.add_header("Content-Type", "application/json")
        if token:
            req.add_header("Authorization", f"Bearer {token}")
        try:
            with (opener or self.session).open(req, timeout=30) as r:
                return r.status, json.loads(r.read() or b"null")
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read() or b"null")

    @staticmethod
    def ok(status, body, what):
        if status >= 300:
            sys.exit(f"{what}: {status} {body}")
        return body

    def token(self, name, permissions):
        """A token the way an admin makes one for POP: a role holding only
        `permissions`. Its secret is never written down."""
        role = self.ok(*self.call("POST", "/api/v1/roles", {
            "name": name, "description": "POP's own", "permissions": permissions}), "the role")["role"]["id"]
        return self.ok(*self.call("POST", "/api/v1/tokens", {"name": name, "role_ids": [role]}), "the token")["secret"]

    def record(self, name, method, path, token, body=None):
        """Ask as POP asks, with POP's token, and keep the answer."""
        # One answer per request: the fake keys them by request, so a second
        # would silently replace the first. A request with a body is told
        # apart by it.
        same = [n for n, r in self.recorded.items()
                if (r["method"], r["path"], r.get("request"), r.get("_token")) == (method, path, body, token)]
        if same:
            sys.exit(f"{name} asks what {same[0]} asked: record each request once")
        status, answer = self.call(method, path, body, token=token, opener=self.anon)
        r = {"method": method, "path": path, "status": status, "body": answer, "_token": token}
        if body is not None:
            r["request"] = body
        self.recorded[name] = r
        return status, answer

    def ws_open(self, path, token):
        """A WebSocket to BAM!, with POP's token: enough of RFC 6455 to read text."""
        u = urllib.parse.urlsplit(self.base)
        s = socket.create_connection((u.hostname, u.port or 80), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        s.sendall((f"GET {path} HTTP/1.1\r\nHost: {u.netloc}\r\nUpgrade: websocket\r\n"
                   f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                   f"Authorization: Bearer {token}\r\n\r\n").encode())
        head = b""
        while b"\r\n\r\n" not in head:
            head += s.recv(1)
        if b" 101 " not in head.split(b"\r\n")[0]:
            sys.exit(f"the live connection was refused: {head!r}")
        return s

    @staticmethod
    def ws_text(s):
        """The next text frame (pings and the like skipped)."""
        def exact(n):
            b = b""
            while len(b) < n:
                chunk = s.recv(n - len(b))
                if not chunk:
                    sys.exit("the live connection closed")
                b += chunk
            return b
        while True:
            b1, b2 = exact(2)
            n = b2 & 0x7F
            if n == 126:
                n = int.from_bytes(exact(2), "big")
            elif n == 127:
                n = int.from_bytes(exact(8), "big")
            payload = exact(n)
            if b1 & 0x0F == 1:
                return json.loads(payload)

    @classmethod
    def ws_drain(cls, s, quiet=1.5):
        """Every frame until BAM! has said nothing for `quiet` seconds: one
        change can send several (a use, and the flags it moved)."""
        frames = []
        s.settimeout(quiet)
        try:
            while True:
                frames.append(cls.ws_text(s))
        except (socket.timeout, TimeoutError):
            pass
        finally:
            s.settimeout(10)
        return frames

    def write(self, version, file, ids, secrets):
        """Write the recording, with no token's secret in it."""
        out = os.path.join(ROOT, "crates", "pop-integrations", "tests", "recordings", version)
        os.makedirs(out, exist_ok=True)
        for r in self.recorded.values():
            r.pop("_token", None)  # never write a token down
        path = os.path.join(out, file)
        with open(path, "w") as f:
            json.dump({"bam": version, "ids": ids, "recorded": self.recorded}, f, indent=1, sort_keys=True)
            f.write("\n")
        written = open(path).read()
        for s in secrets:
            assert s not in written, "a token's secret reached the recording"
        print(f"recorded {len(self.recorded)} answers from BAM! {version} into {path}")
