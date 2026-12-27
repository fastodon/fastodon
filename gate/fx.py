# Test helpers: the gate's settings, an HTTP client with cookies, Mastodon sign-in and OAuth, and a
# pass/fail recorder. Settings come from tmp/gate.json (GATE_CONFIG names another file); tokens,
# state and media go to tmp/gate/.
import base64, hashlib, html, http.cookiejar, json, os, re, secrets, select, subprocess, sys, time, traceback, urllib.error, urllib.parse, urllib.request

GATE = os.path.dirname(os.path.abspath(__file__))
_ROOT = os.path.dirname(GATE)
CONFIG = json.load(open(os.environ.get("GATE_CONFIG", os.path.join(_ROOT, "tmp/gate.json"))))
OUT = os.path.join(_ROOT, "tmp/gate")
MEDIA = os.path.join(OUT, "media")
A, B, UP, HOOKS = CONFIG["a"], CONFIG["b"], CONFIG["up"], CONFIG["hooks"]
A_HOST, B_HOST, UP_HOST = (urllib.parse.urlsplit(url).hostname for url in (A, B, UP))
LOGINS = {name: tuple(login) for name, login in CONFIG["accounts"].items()}
os.makedirs(OUT, exist_ok=True)

RESULTS = []


def state(name):
    return os.path.join(OUT, name)


def address(name):
    """The mail address of the test account `name`."""
    return CONFIG["mail"].format(name)


def ssh(cmd):
    return subprocess.run(["ssh", "-o", "BatchMode=yes", CONFIG["ssh"], cmd], capture_output=True, text=True).stdout


def check(name, ok, detail=""):
    RESULTS.append((name, bool(ok), detail))
    print(("  ok   " if ok else "  FAIL ") + name + ("" if ok else "  -- " + str(detail)[:400]), flush=True)
    return bool(ok)


def summary():
    failed = [r for r in RESULTS if not r[1]]
    print("\n%d checks, %d failed" % (len(RESULTS), len(failed)))
    for name, _, detail in failed:
        print("  FAIL " + name + "  -- " + str(detail)[:300])
    if failed:
        sys.exit(1)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Response:
    def __init__(self, status, headers, body, url):
        self.status, self.headers, self.body, self.url = status, headers, body, url

    @property
    def text(self):
        return self.body.decode("utf-8", "replace")

    @property
    def json(self):
        try:
            return json.loads(self.body)
        except Exception:
            return None

    def header(self, name):
        return self.headers.get(name)

    def __repr__(self):
        return "<%s %s %s>" % (self.status, self.url, self.text[:300])


# Apps outlive a run: registering is throttled to 5 per 10 minutes per IP.
_APPS_FILE = state("apps.json")
_APPS = {tuple(k.split("\x1f")): v for k, v in (json.load(open(_APPS_FILE)) if os.path.exists(_APPS_FILE) else {}).items()}


def register_app(base, scopes, name):
    """The app registered on `base` for `scopes`, registering it once."""
    key = (base.rstrip("/"), scopes, name)
    if key not in _APPS:
        r = Client(base).post("/api/v1/apps", {"client_name": name, "redirect_uris": "urn:ietf:wg:oauth:2.0:oob", "scopes": scopes, "website": "https://example.org"}, token=False)
        if r.status != 200:
            raise RuntimeError("app: %s" % r)
        _APPS[key] = r.json
        _save_apps()
    return _APPS[key]


def _save_apps():
    json.dump({"\x1f".join(k): v for k, v in _APPS.items()}, open(_APPS_FILE, "w"))


class Client:
    def __init__(self, base, token=None):
        self.base = base.rstrip("/")
        self.token = token
        self.jar = http.cookiejar.CookieJar()
        self.follow = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
        self.nofollow = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar), NoRedirect)
        self.csrf = None

    def url(self, path):
        return path if path.startswith("http") else self.base + path

    def request(self, method, path, data=None, json_body=None, files=None, headers=None, token=True, follow=True, timeout=60):
        h = {"User-Agent": "fastodon-release-test", "Accept": "application/json, text/html;q=0.9, */*;q=0.8"}
        if token and self.token:
            h["Authorization"] = "Bearer " + self.token
        body = None
        if files is not None:
            boundary = "----fx" + secrets.token_hex(8)
            parts = []
            for k, v in (data or {}).items():
                for item in (v if isinstance(v, list) else [v]):
                    parts.append(("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n" % (boundary, k, item)).encode())
            for k, (fname, content, ctype) in files.items():
                parts.append(("--%s\r\nContent-Disposition: form-data; name=\"%s\"; filename=\"%s\"\r\nContent-Type: %s\r\n\r\n" % (boundary, k, fname, ctype)).encode() + content + b"\r\n")
            parts.append(("--%s--\r\n" % boundary).encode())
            body = b"".join(parts)
            h["Content-Type"] = "multipart/form-data; boundary=" + boundary
        elif json_body is not None:
            body = json.dumps(json_body).encode()
            h["Content-Type"] = "application/json"
        elif data is not None:
            pairs = []
            for k, v in data.items():
                for item in (v if isinstance(v, list) else [v]):
                    pairs.append((k, item))
            body = urllib.parse.urlencode(pairs).encode()
            h["Content-Type"] = "application/x-www-form-urlencoded"
        h.update(headers or {})
        req = urllib.request.Request(self.url(path), data=body, headers=h, method=method)
        opener = self.follow if follow else self.nofollow
        for attempt in (1, 2):
            try:
                with opener.open(req, timeout=timeout) as r:
                    return Response(r.status, r.headers, r.read(), r.url)
            except urllib.error.HTTPError as e:
                return Response(e.code, e.headers, e.read(), self.url(path))
            except urllib.error.URLError as e:
                # The network path to the test server now and then resets a TLS handshake. Nothing
                # was sent yet, so that alone is tried again, once.
                if attempt == 2 or "do_handshake" not in "".join(traceback.format_tb(getattr(e.reason, "__traceback__", None))):
                    raise

    def get(self, path, **kw):
        return self.request("GET", path, **kw)

    def post(self, path, data=None, **kw):
        return self.request("POST", path, data=data, **kw)

    def put(self, path, data=None, **kw):
        return self.request("PUT", path, data=data, **kw)

    def patch(self, path, data=None, **kw):
        return self.request("PATCH", path, data=data, **kw)

    def delete(self, path, **kw):
        return self.request("DELETE", path, **kw)

    # --- web forms
    def form_token(self, page_text):
        m = re.search(r'name="authenticity_token" value="([^"]+)"', page_text) or re.search(r'name="csrf-token" content="([^"]+)"', page_text)
        return html.unescape(m.group(1)) if m else None

    def submit(self, page_path, action, fields, method="post", follow=True, files=None):
        page = self.get(page_path, token=False)
        fields = dict(fields)
        fields["authenticity_token"] = self.form_token(page.text)
        if method != "post":
            fields["_method"] = method
        return self.request("POST", action, data=fields, files=files, token=False, follow=follow)

    def sign_in(self, email, password, otp=None):
        r = self.submit("/auth/sign_in", "/auth/sign_in", {"user[email]": email, "user[password]": password}, follow=False)
        if otp is not None and r.status == 200 and "otp_attempt" in r.text:
            r = self.submit_otp(r, otp() if callable(otp) else otp)
        return r

    def submit_otp(self, page, code):
        """Answers the sign-in code prompt on `page`."""
        return self.request("POST", "/auth/sign_in", data={"authenticity_token": self.form_token(page.text), "user[otp_attempt]": code}, token=False, follow=False)

    def relationship(self, account_id):
        return (self.get("/api/v1/accounts/relationships?id[]=%s" % account_id).json or [{}])[0]

    def media(self, media_id):
        """The attachment once processed, else None."""
        r = self.get("/api/v1/media/" + media_id)
        return r.json if r.status == 200 and r.json.get("url") else None

    def stream(self, seconds, out, channels, stderr=subprocess.DEVNULL):
        """Collects `channels` into `out` for `seconds`, in the background, once connected."""
        proc = subprocess.Popen(["bun", GATE + "/stream.ts", self.base, self.token, str(seconds), out] + channels, stdout=subprocess.PIPE, stderr=stderr, text=True)
        if select.select([proc.stdout], [], [], 30)[0]:
            proc.stdout.readline()
        return proc

    def submit_form(self, page, action, changes, files=None, index=0):
        """Posts the form on `page` whose action is `action`, its fields kept but for `changes`."""
        fields, form = form_fields(page.text, index, action)
        fields.update(changes)
        return self.request("POST", form["action"], data=fields, files=files, token=False)

    def answer_challenge(self, r, password):
        """Answers a password challenge if the page `r` asks for one."""
        if r.status == 200 and "form_challenge[current_password]" in r.text:
            fields, form = form_fields(r.text, 0)
            fields["form_challenge[current_password]"] = password
            # An empty action posts back to the challenged URL, as a browser does.
            return self.request("POST", form["action"] or urllib.parse.urlsplit(r.url).path, data=fields, token=False)
        return r

    def oauth(self, scopes="read write follow push", pkce=False, name="fx tests"):
        app = register_app(self.base, scopes, name)
        params = {"client_id": app["client_id"], "redirect_uri": "urn:ietf:wg:oauth:2.0:oob", "response_type": "code", "scope": scopes}
        verifier = None
        if pkce:
            verifier = secrets.token_urlsafe(48)
            params["code_challenge"] = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
            params["code_challenge_method"] = "S256"
        r = page = self.get("/oauth/authorize?" + urllib.parse.urlencode(params), token=False)
        # An app this user already authorized gets its code without asking again.
        if any(f["action"].split("?")[0] == "/oauth/authorize" for f in Forms(page.text).forms):
            fields, _ = form_fields(page.text, 0, "/oauth/authorize")
            if "authenticity_token" not in fields or "_method" in fields:
                raise RuntimeError("no authorize form: %s %s" % (page.status, page.text[:500]))
            r = self.request("POST", "/oauth/authorize", data=fields, token=False, follow=True)
        m = re.search(r'code=([\w-]+)', r.url) or re.search(r'class="oauth-code"[^>]*value="([^"]+)"', r.text) or re.search(r'<code>([\w-]+)</code>', r.text) or re.search(r'value="([\w-]{20,})"[^>]*readonly', r.text)
        if not m:
            raise RuntimeError("no code: %s %s" % (r.url, r.text[:800]))
        tok = {"grant_type": "authorization_code", "code": m.group(1), "client_id": app["client_id"], "client_secret": app["client_secret"], "redirect_uri": "urn:ietf:wg:oauth:2.0:oob"}
        if verifier:
            tok["code_verifier"] = verifier
        t = self.post("/oauth/token", tok, token=False)
        if t.status != 200:
            raise RuntimeError("token: %s" % t)
        return t.json["access_token"], app


from html.parser import HTMLParser


class Forms(HTMLParser):
    """Every <form> of a page: its action, method and the values it would submit by default."""

    def __init__(self, text):
        super().__init__(convert_charrefs=True)
        self.forms, self.current, self.select, self.textarea = [], None, None, None
        self.feed(text)

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "form":
            self.current = {"action": a.get("action", ""), "method": a.get("method", "get"), "fields": [], "html_id": a.get("id")}
            self.forms.append(self.current)
        elif self.current is None:
            return
        elif tag == "input" and a.get("name"):
            kind = a.get("type", "text")
            if kind in ("checkbox", "radio") and "checked" not in a:
                return
            if kind in ("submit", "button", "image", "file"):
                return
            self.current["fields"].append((a["name"], a.get("value", "on" if kind in ("checkbox", "radio") else "")))
        elif tag == "select" and a.get("name"):
            self.select = [a["name"], None, None]
        elif tag == "option" and self.select is not None:
            if self.select[2] is None:
                self.select[2] = a.get("value", "")
            if "selected" in a:
                self.select[1] = a.get("value", "")
        elif tag == "textarea" and a.get("name"):
            self.textarea = [a["name"], ""]

    def handle_data(self, data):
        if self.textarea is not None:
            self.textarea[1] += data

    def handle_endtag(self, tag):
        if tag == "form":
            self.current = None
        elif tag == "select" and self.select is not None and self.current is not None:
            self.current["fields"].append((self.select[0], self.select[1] if self.select[1] is not None else (self.select[2] or "")))
            self.select = None
        elif tag == "textarea" and self.textarea is not None and self.current is not None:
            self.current["fields"].append(tuple(self.textarea))
            self.textarea = None


def form_fields(text, index=0, action=None):
    forms = Forms(text).forms
    if action is not None:
        forms = [f for f in forms if f["action"].split("?")[0] == action]
    if len(forms) <= index:
        page = re.sub(r"<(script|style)\b.*?</\1>", "", text, flags=re.S)
        raise RuntimeError("no form %r: %s" % (action, re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", page))[:600]))
    f = forms[index]
    out = {}
    for k, v in f["fields"]:
        out.setdefault(k, [])
        out[k].append(v)
    return {k: (v[0] if len(v) == 1 else v) for k, v in out.items()}, f


# The instance of each configured account, and the scopes its checks use.
_ACCOUNTS = {"admin": (A, "read write follow push admin:read admin:write"), "fed1": (A, "read write follow push"),
             "fedlock": (A, "read write follow push"), "alice": (B, "read write follow push admin:read admin:write")}


def token(name):
    """An access token for the configured account `name`, made once by signing in as a person does."""
    path = state(name + "_token")
    if not os.path.exists(path):
        base, scopes = _ACCOUNTS[name]
        client = Client(base)
        client.sign_in(*LOGINS[name])
        client.token, _ = client.oauth(scopes)
        open(path, "w").write(client.token)
    return open(path).read().strip()


def up_fresh():
    """Starts the up stack over from upstream's own empty database, so populate meets a new instance,
    and has A forget the old one, whose keys A would otherwise trust for a day, as upstream does."""
    out = ssh("cd /root/up && docker compose down >/dev/null 2>&1 && rm -rf postgres14 redis public/system && install -d -o 991 -g 991 public/system"
              " && docker compose -f docker-compose.mastodon.yml up -d --wait db redis >/dev/null 2>&1"
              " && docker compose -f docker-compose.mastodon.yml run --rm -T web bundle exec rails db:setup >/dev/null 2>&1"
              " && docker compose -f docker-compose.mastodon.yml down >/dev/null 2>&1"
              " && /root/mctl domains purge %s >/dev/null 2>&1 && echo fresh" % UP_HOST)
    # Apps registered on the old instance are gone with it.
    for key in [k for k in _APPS if k[0] == UP.rstrip("/")]:
        del _APPS[key]
    _save_apps()
    return "fresh" in out


def up_switch(to):
    """Runs "mastodon" or "fastodon" on the up stack, its other compose files set aside."""
    if to == "mastodon":
        moves = "mv compose.override.yml compose.override.yml.aside && mv compose.yml compose.fastodon.yml && mv docker-compose.mastodon.yml docker-compose.yml"
    else:
        moves = "mv docker-compose.yml docker-compose.mastodon.yml && mv compose.fastodon.yml compose.yml && mv compose.override.yml.aside compose.override.yml"
    ssh("cd /root/up && docker compose down >/dev/null 2>&1 && %s && docker compose up -d >/dev/null 2>&1" % moves)
    return healthy(3100, 900, 10)


def healthy(port, timeout=60, interval=2):
    return wait_for(lambda: "OK" in ssh("curl -s 127.0.0.1:%d/health" % port), timeout, interval)


def resolve_account(client, acct):
    """The account `acct` as `client`'s server knows it, looked up remotely if need be."""
    acct = acct.lstrip("@")
    r = client.get("/api/v2/search?" + urllib.parse.urlencode({"q": acct, "resolve": "true", "type": "accounts"}))
    found = [a for a in (r.json or {}).get("accounts", []) if a["acct"] in (acct, acct.split("@")[0])]
    return found[0] if found else None


def find_status(client, url):
    """The post at `url` as `client`'s server knows it, looked up remotely if need be."""
    r = client.get("/api/v2/search?" + urllib.parse.urlencode({"q": url, "resolve": "true", "type": "statuses"}))
    hits = (r.json or {}).get("statuses", [])
    return hits[0] if hits else None


def wait_for(fn, timeout=60, interval=2):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        last = fn()
        if last:
            return last
        time.sleep(interval)
    return last


def totp(secret_b32, at=None):
    key = base64.b32decode(secret_b32.upper() + "=" * (-len(secret_b32) % 8))
    counter = int((at or time.time()) // 30)
    import hmac, struct
    digest = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    offset = digest[-1] & 15
    code = (struct.unpack(">I", digest[offset:offset + 4])[0] & 0x7FFFFFFF) % 1000000
    return "%06d" % code
