import urllib.parse
# Account lifecycle on A, signed in through the web pages as a person would.
import io, sys, zipfile
from fx import *
from mail import wait_mail, now_ms


def sidekiq_scheduled():
    return ssh("redis-cli -n 0 zrange schedule 0 -1").splitlines()

BASE = A
ADMIN = Client(BASE, token("admin"))
RUN = "u" + secrets.token_hex(3)
PASSWORD = "Pw-" + secrets.token_hex(8)


def link(html_text, pattern):
    m = re.search(r'href="([^"]*%s[^"]*)"' % pattern, html_text)
    return html.unescape(m.group(1)) if m else None


def challenge(client, r, password):
    """Answers a password challenge if the page asks for one."""
    if r.status == 200 and "form_challenge[current_password]" in r.text:
        fields, form = form_fields(r.text, 0)
        fields["form_challenge[current_password]"] = password
        # An empty action posts back to the challenged URL, as a browser does.
        return client.request("POST", form["action"] or urllib.parse.urlsplit(r.url).path, data=fields, token=False)
    return r


def submit_form(client, page, action, changes, files=None, index=0):
    fields, form = form_fields(page.text, index, action)
    fields.update(changes)
    if files:
        return client.request("POST", form["action"], data=fields, files=files, token=False)
    return client.request("POST", form["action"], data=fields, token=False)


print("— registrations")
inst = Client(BASE).get("/api/v2/instance").json
print("   registrations:", inst["registrations"])
ADMIN.sign_in(*LOGINS["admin"])
page = ADMIN.get("/admin/settings/registrations", token=False)
r = submit_form(ADMIN, page, "/admin/settings/registrations", {"form_admin_settings[registrations_mode]": "approved", "form_admin_settings[require_invite_text]": "0"})
check("admin sets registrations to approval", 'selected="selected" value="approved"' in ADMIN.get("/admin/settings/registrations", token=False).text, r.status)

print("— web sign-up")
U = Client(BASE)
addr = address(RUN)
page = U.get("/auth/sign_up", token=False)
if "accept" in page.text and "user[email]" not in page.text:
    acc = re.search(r'name="accept" value="([^"]+)"', page.text) or re.search(r'accept=([0-9a-f]+)', page.text)
    page = U.get("/auth/sign_up?accept=" + acc.group(1), token=False)
check("sign-up form shown", "user[email]" in page.text, page.status)
time.sleep(4)
since = now_ms()
r = submit_form(U, page, "/auth", {"user[account_attributes][username]": RUN, "user[email]": addr, "user[password]": PASSWORD, "user[password_confirmation]": PASSWORD, "user[agreement]": "1", "user[invite_request_attributes][text]": "testing sign-up"})
check("sign-up accepted", r.status == 200 and ("/auth/setup" in r.url or "confirm" in r.text.lower()), (r.status, r.url, r.text[-600:]))
chk = U.get("/api/v1/emails/check_confirmation", token=False)
check("check_confirmation with session says false", chk.status == 200 and chk.text.strip() == "false", chk)
m = wait_mail(addr, "confirm", since)
check("confirmation email sent", m, addr)
if m:
    url = link(m["html"], "confirmation_token")
    check("confirmation link absolute", url and url.startswith(BASE), url)
    r = U.get(url, token=False)
    if r.status == 200 and "confirmation_token" in r.text and "<form" in r.text:
        r = submit_form(U, r, None, {}) if False else r
    check("confirmation accepted", r.status == 200, (r.status, r.url))
chk = U.get("/api/v1/emails/check_confirmation", token=False)
check("check_confirmation now true", chk.text.strip() == "true", chk)
pending = wait_for(lambda: [a for a in ADMIN.get("/api/v2/admin/accounts?status=pending").json if a["username"] == RUN], 30)
check("account awaits approval", pending, ADMIN.get("/api/v2/admin/accounts?status=pending"))
admin_mail = wait_mail(LOGINS["admin"][0], "up for review.*" + RUN, since)
check("admin emailed about pending account", admin_mail)
if pending:
    r = ADMIN.post("/api/v1/admin/accounts/%s/approve" % pending[0]["id"])
    check("admin approves via API", r.status == 200, r)
# Upstream sends the welcome mail an hour after approval (deliver_later wait: 1.hour).
welcome = [j for j in sidekiq_scheduled() if "welcome" in j and json.loads(j)["created_at"] >= since]
check("welcome email scheduled", welcome, sidekiq_scheduled()[-3:])
U2 = Client(BASE)
r = U2.sign_in(addr, PASSWORD)
check("new user signs in", r.status == 302, r)
home = U2.get("/home", token=False)
check("new user's home page", home.status == 200 and "initial-state" in home.text, home.status)
U2.token, _ = U2.oauth("read write follow push")
me = U2.get("/api/v1/accounts/verify_credentials").json
check("new user's API works", me and me["username"] == RUN, me)

print("— API sign-up")
app = register_app(BASE, "read write", "signup test")
cc = Client(BASE).post("/oauth/token", {"grant_type": "client_credentials", "client_id": app["client_id"], "client_secret": app["client_secret"], "scope": "read write"}).json
API = Client(BASE, cc["access_token"])
api_name = RUN + "api"
api_addr = address(api_name)
since2 = now_ms()
r = API.post("/api/v1/accounts", {"username": api_name, "email": api_addr, "password": PASSWORD, "agreement": "true", "locale": "en", "reason": "api test"})
check("API sign-up returns a token", r.status == 200 and r.json.get("access_token"), r)
if r.status == 200:
    T = Client(BASE, r.json["access_token"])
    check("API sign-up confirmation email", wait_mail(api_addr, "confirm", since2))
    r = T.post("/api/v1/emails/confirmations")
    check("resend confirmation (same app)", r.status == 200, r)
    r = T.get("/api/v1/accounts/verify_credentials")
    check("unconfirmed token is refused (403)", r.status == 403, r)

print("— two-factor")
U2.sign_in(addr, PASSWORD)
page = U2.get("/settings/otp_authentication", token=False)
# The set-up button is a data-method=post link (rails-ujs).
check("2FA set-up link shown", re.search(r'<a data-method="post"[^>]*href="/settings/otp_authentication"', page.text), page.text[-400:])
r = challenge(U2, U2.request("POST", "/settings/otp_authentication", data={"authenticity_token": U2.form_token(page.text)}, token=False), PASSWORD)
conf = r if "otp_attempt" in r.text else U2.get("/settings/two_factor_authentication/confirmation/new", token=False)
# Shown in groups of four, as upstream's view does.
secret = re.search(r'<samp class="qr-alternative__code">([A-Z2-7 ]{16,})</samp>', conf.text)
secret = secret and re.match(r"(.*)", secret.group(1).replace(" ", ""))
check("TOTP secret shown", secret, conf.text[:300])
if secret:
    since3 = now_ms()
    r = submit_form(U2, conf, "/settings/two_factor_authentication/confirmation", {"form_two_factor_confirmation[otp_attempt]": totp(secret.group(1))})
    codes = re.findall(r'<li[^>]*>\s*(?:<samp>)?([0-9a-f]{10,})(?:</samp>)?\s*</li>', r.text)
    check("2FA enabled, recovery codes shown", r.status == 200 and len(codes) >= 5, (r.status, r.url, r.text[:300]))
    check("2FA enabled email", wait_mail(addr, "two-factor|2fa|authentication", since3, 30))
    V = Client(BASE)
    r = V.sign_in(addr, PASSWORD)
    check("sign-in asks for the code", r.status == 200 and "otp_attempt" in r.text, r.status)
    r = V.request("POST", "/auth/sign_in", data={"authenticity_token": V.form_token(r.text), "user[otp_attempt]": "000000"}, token=False, follow=False)
    check("wrong code refused", r.status == 200 and "otp_attempt" in r.text, r.status)
    # A code is good once: wait for the time step after the one that confirmed 2FA.
    time.sleep(31 - time.time() % 30)
    r = V.request("POST", "/auth/sign_in", data={"authenticity_token": V.form_token(r.text), "user[otp_attempt]": totp(secret.group(1))}, token=False, follow=False)
    check("right code signs in", r.status == 302, (r.status, r.text[:200]))
    if codes:
        W = Client(BASE)
        r = W.sign_in(addr, PASSWORD)
        r = W.request("POST", "/auth/sign_in", data={"authenticity_token": W.form_token(r.text), "user[otp_attempt]": codes[0]}, token=False, follow=False)
        check("recovery code signs in", r.status == 302, r.status)
    page = V.get("/settings/two_factor_authentication_methods", token=False)
    # The disable button is a data-method=post link (rails-ujs).
    dis = re.search(r'<a[^>]*data-method="post"[^>]*href="(/settings/two_factor_authentication_methods/disable)"', page.text)
    check("2FA disable control found", dis, page.text[-600:])
    if dis:
        since_dis = now_ms()
        r = challenge(V, V.request("POST", dis.group(1), data={"authenticity_token": V.form_token(page.text)}, token=False), PASSWORD)
        check("2FA disabled", "otp_attempt" not in Client(BASE).sign_in(addr, PASSWORD).text, (r.status, r.url))
        check("2FA disabled email", wait_mail(addr, "two-factor|2fa|authentication", since_dis, 30))

print("— password and email")
page = U2.get("/auth/edit", token=False)
since4 = now_ms()
NEWPW = PASSWORD + "x"
idx = [i for i, f in enumerate(Forms(page.text).forms) if any(k == "user[password]" for k, _ in f["fields"]) or 'user[password]' in page.text][0]
fields, form = form_fields(page.text, idx, "/auth")
fields.update({"user[current_password]": PASSWORD, "user[password]": NEWPW, "user[password_confirmation]": NEWPW})
r = U2.request("POST", "/auth", data=fields, token=False)
check("password changed", r.status == 200 and Client(BASE).sign_in(addr, NEWPW).status == 302, (r.status, r.url))
check("password-changed email", wait_mail(addr, "password", since4, 30))
newaddr = address(RUN + "new")
page = U2.get("/auth/edit", token=False)
fields, form = form_fields(page.text, 0, "/auth")
fields.update({"user[email]": newaddr, "user[current_password]": NEWPW})
fields.pop("user[password]", None); fields.pop("user[password_confirmation]", None)
r = U2.request("POST", "/auth", data=fields, token=False)
m = wait_mail(newaddr, "confirm", since4, 30)
check("email change sends confirmation to new address", m, (r.status, r.url))
if m:
    U2.get(link(m["html"], "confirmation_token"), token=False)
    check("new email confirmed and usable", Client(BASE).sign_in(newaddr, NEWPW).status == 302)
    addr = newaddr
check("old address notified of change", wait_mail(address(RUN), "e-mail|email", since4, 30))

since5 = now_ms()
R = Client(BASE)
page = R.get("/auth/password/new", token=False)
fields, form = form_fields(page.text, 0, "/auth/password")
fields["user[email]"] = addr
r = R.request("POST", "/auth/password", data=fields, token=False)
m = wait_mail(addr, "reset|password", since5, 30)
reset = m and link(m["html"], "reset_password_token")
check("password reset email with link", reset, (r.status, m and m["subject"]))
if reset:
    page = R.get(reset, token=False)
    fields, form = form_fields(page.text, 0, "/auth/password")
    RESETPW = NEWPW + "r"
    fields.update({"user[password]": RESETPW, "user[password_confirmation]": RESETPW})
    r = R.request("POST", "/auth/password", data=fields, token=False)
    check("password reset by link", Client(BASE).sign_in(addr, RESETPW).status == 302, (r.status, r.url))
    check("reset password-changed email", wait_mail(addr, "password.*chang|chang.*password", since5, 30))
    NEWPW = RESETPW
    U2 = Client(BASE)
    U2.sign_in(addr, NEWPW)

print("— exports and imports")
U2.token, _ = U2.oauth("read write follow push")
fed1 = U2.get("/api/v1/accounts/lookup?acct=fed1").json
U2.post("/api/v1/accounts/%s/follow" % fed1["id"])
lst = U2.post("/api/v1/lists", {"title": "export list"}).json
U2.post("/api/v1/lists/%s/accounts" % lst["id"], {"account_ids[]": fed1["id"]})
for name in ["follows", "lists", "blocks", "mutes", "domain_blocks", "bookmarks"]:
    r = U2.get("/settings/exports/%s.csv" % name, token=False)
    check("export %s.csv" % name, r.status == 200 and "csv" in (r.header("Content-Type") or ""), (r.status, r.header("Content-Type")))
    if name == "follows":
        check("follows.csv lists fed1", "fed1@" + A_HOST in r.text, r.text[:200])
csv = ("Account address,Show boosts,Notify on new posts,Languages\nfedlock@%s,true,false,\n" % A_HOST).encode()
page = U2.get("/settings/imports", token=False)
fields, form = form_fields(page.text, 0, "/settings/imports")
fields.update({"form_import[type]": "following", "form_import[mode]": "merge"})
r = U2.request("POST", "/settings/imports", data=fields, files={"form_import[data]": ("following.csv", csv, "text/csv")}, token=False)
check("import uploaded", r.status == 200, (r.status, r.url, r.text[:300]))
# Confirm is a data-method=post link (rails-ujs).
confirm = re.search(r'href="(/settings/imports/\d+/confirm)"', r.text)
check("import confirm link shown", confirm and 'data-method="post"' in r.text, r.text[-400:])
if confirm:
    r = U2.request("POST", confirm.group(1), data={"authenticity_token": U2.form_token(r.text)}, token=False)
fedlock = U2.get("/api/v1/accounts/lookup?acct=fedlock").json
check("import followed fedlock (requested, locked)", wait_for(lambda: (lambda rel: rel["following"] or rel["requested"])(U2.get("/api/v1/accounts/relationships?id[]=" + fedlock["id"]).json[0]), 60))
rel = U2.get("/api/v1/accounts/relationships?id[]=" + fedlock["id"]).json[0]
check("imported follow has no language filter", rel.get("languages") is None, rel)

print("— archive")
page = U2.get("/settings/export", token=False)
since5 = now_ms()
# "Request your archive" is a data-method=post link (rails-ujs).
req = re.search(r'<a[^>]*data-method="post"[^>]*href="(/settings/export)"|<a[^>]*href="(/settings/export)"[^>]*data-method="post"', page.text)
r = U2.request("POST", "/settings/export", data={"authenticity_token": U2.form_token(page.text)}, token=False) if req else None
check("archive requested", r and r.status == 200, page.text[-400:])
m = wait_mail(addr, "archive", since5, 180)
check("archive-ready email", m)
if m:
    dl = link(m["html"], "/backups/")
    r = U2.get(dl, token=False)
    ok = r.status == 200 and r.body[:2] == b"PK"
    check("archive downloads as zip", ok, (dl, r.status, r.body[:20]))
    if ok:
        z = zipfile.ZipFile(io.BytesIO(r.body))
        names = z.namelist()
        check("archive has actor, outbox, likes, bookmarks", all(n in names for n in ["actor.json", "outbox.json", "likes.json", "bookmarks.json"]), names[:20])
        actor = json.loads(z.read("actor.json"))
        check("archive actor is this account", actor.get("preferredUsername") == RUN, actor.get("preferredUsername"))

print("— apps and sessions")
tok2, app2 = U2.oauth("read", name="revoke me")
probe = Client(BASE, tok2)
check("second app token works", probe.get("/api/v1/accounts/verify_credentials").status == 200)
listed = U2.get("/oauth/authorized_applications", token=False).json
app_id = [a["id"] for a in listed or [] if a["name"] == "revoke me"]
check("authorized apps listed (JSON, as Doorkeeper answers)", app_id, listed)
page = U2.get("/oauth/authorized_applications", token=False, headers={"Accept": "text/html"})
# Revoke is a data-method=delete link (rails-ujs).
link_ok = app_id and ('href="/oauth/authorized_applications/%s"' % app_id[0]) in page.text and 'data-method="delete"' in page.text
check("revoke link shown", link_ok, page.text[-400:])
if app_id:
    # A browser's Accept: Doorkeeper redirects HTML and answers JSON with 204.
    r = U2.request("POST", "/oauth/authorized_applications/%s" % app_id[0], data={"_method": "delete", "authenticity_token": U2.form_token(page.text)}, token=False, headers={"Accept": "text/html"})
    check("app revoked", r.status == 200 and not any(a["id"] == app_id[0] for a in U2.get("/oauth/authorized_applications", token=False).json), r.status)
check("revoked token refused (401)", probe.get("/api/v1/accounts/verify_credentials").status == 401)
r = U2.get("/auth/edit", token=False, headers={"Accept": "text/html"})
check("sessions listed on the account page", r.status == 200 and "/settings/sessions/" in r.text, r.status)

print("— delete account")
U3 = Client(BASE)
U3.sign_in(addr, NEWPW)
page = U3.get("/settings/delete", token=False)
r = submit_form(U3, page, "/settings/delete", {"form_delete_confirmation[username]": RUN, "form_delete_confirmation[password]": NEWPW})
check("account deletion accepted", r.status == 200 and "/auth/sign_in" in r.url, (r.status, r.url))
# One attempt: polling would run into the sign-in throttle (25 per 5 minutes per IP).
time.sleep(5)
r = Client(BASE).sign_in(addr, NEWPW)
check("deleted account can't sign in (422, Devise error_status)", r.status == 422 and 'Invalid e-mail address or password' in r.text, r.status)
check("deleted actor gone (410/404)", wait_for(lambda: Client(BASE).get("/users/" + RUN, headers={"Accept": "application/activity+json"}).status in (404, 410), 120))
summary()
