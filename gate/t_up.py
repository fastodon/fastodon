# Cross-version test on the up instance.
#   t_up.py populate                 on upstream Mastodon 5.0: accounts, 2FA, sessions, posts, media, follows, ...
#   t_up.py schedule <who> <minutes> a status that comes due after the next switch
#   t_up.py verify [<who>]           on whatever runs now: everything populate made still works, then writes more
import json, sys
from fx import *

MODE = sys.argv[1]
BASE = UP
A_BASE = A
STATE = state("up_state.json")
M = MEDIA


def tootctl(*args):
    return ssh("cd /root/up && docker compose run --rm -T web bin/tootctl " + " ".join(args) + " 2>&1")


def password_of(out):
    m = re.search(r"New password: (\S+)", out)
    return m.group(1) if m else None


def save_cookies(client):
    return [(c.name, c.value, c.domain, c.path) for c in client.jar]


def load_cookies(client, cookies):
    for name, value, domain, path in cookies:
        client.jar.set_cookie(http.cookiejar.Cookie(0, name, value, None, False, domain, True, domain.startswith("."), path, True, True, None, False, None, None, {}))


def enable_totp(client, password):
    page = client.get("/settings/otp_authentication", token=False)
    r = client.request("POST", "/settings/otp_authentication", data={"authenticity_token": client.form_token(page.text)}, token=False)
    if "form_challenge[current_password]" in r.text:
        fields, form = form_fields(r.text, 0)
        fields["form_challenge[current_password]"] = password
        # An empty action posts back to the challenged URL, as a browser does.
        r = client.request("POST", form["action"] or urllib.parse.urlsplit(r.url).path, data=fields, token=False)
    conf = r if "otp_attempt" in r.text else client.get("/settings/two_factor_authentication/confirmation/new", token=False)
    # Shown in groups of four.
    secret = re.search(r'<samp class="qr-alternative__code">([A-Z2-7 ]{16,})</samp>', conf.text).group(1).replace(" ", "")
    fields, form = form_fields(conf.text, 0, "/settings/two_factor_authentication/confirmation")
    fields["form_two_factor_confirmation[otp_attempt]"] = totp(secret)
    r = client.request("POST", form["action"], data=fields, token=False)
    codes = re.findall(r'<li[^>]*>\s*(?:<samp>)?([0-9a-f]{10,})(?:</samp>)?\s*</li>', r.text)
    return secret, codes


if MODE == "populate":
    s = {}
    out = tootctl("accounts create upadmin --email %s --confirmed --role Owner" % address("upadmin"))
    s["admin_pw"] = password_of(out) or password_of(tootctl("accounts modify upadmin --reset-password"))
    tootctl("accounts approve upadmin")
    check("upstream: admin created", s["admin_pw"], out[-300:])
    out = tootctl("accounts create upuser --email %s --confirmed" % address("upuser"))
    s["user_pw"] = password_of(out) or password_of(tootctl("accounts modify upuser --reset-password"))
    tootctl("accounts approve upuser")
    check("upstream: user created", s["user_pw"], out[-300:])
    AD, US = Client(BASE), Client(BASE)
    check("upstream: admin signs in", AD.sign_in(address("upadmin"), s["admin_pw"]).status == 302)
    check("upstream: user signs in", US.sign_in(address("upuser"), s["user_pw"]).status == 302)
    AD.token, _ = AD.oauth("read write follow push admin:read admin:write")
    US.token, _ = US.oauth("read write follow push")
    s["admin_token"], s["user_token"] = AD.token, US.token
    me = AD.get("/api/v1/accounts/verify_credentials").json
    you = US.get("/api/v1/accounts/verify_credentials").json
    s["admin_id"], s["user_id"] = me["id"], you["id"]
    # profile with avatar and fields
    r = AD.request("PATCH", "/api/v1/accounts/update_credentials", data={"note": "upstream admin bio", "fields_attributes[0][name]": "Site", "fields_attributes[0][value]": "https://example.com"}, files={"avatar": ("a.png", open(M + "/base.png", "rb").read(), "image/png")})
    check("upstream: profile with avatar", r.status == 200 and "missing" not in r.json["avatar"], r)
    s["avatar"] = r.json["avatar"]
    # media post, poll, hashtag, pin, DM
    media = AD.post("/api/v2/media", {"description": "upstream image"}, files={"file": ("gps.jpg", open(M + "/gps.jpg", "rb").read(), "image/jpeg")}).json
    wait_for(lambda: AD.get("/api/v1/media/" + media["id"]).json.get("url"), 60)
    st = AD.post("/api/v1/statuses", {"status": "upstream post #crossver", "media_ids[]": media["id"]}).json
    check("upstream: media post", st and st["media_attachments"], st)
    s["status_id"], s["media_url"] = st["id"], st["media_attachments"][0]["url"]
    poll = AD.request("POST", "/api/v1/statuses", json_body={"status": "upstream poll", "poll": {"options": ["a", "b"], "expires_in": 86400}}).json
    s["poll_status"], s["poll_id"] = poll["id"], poll["poll"]["id"]
    AD.post("/api/v1/statuses/%s/pin" % st["id"])
    # follows, favourite, reblog, bookmark, DM, list, filter
    check("upstream: user follows admin", US.post("/api/v1/accounts/%s/follow" % me["id"]).json["following"])
    US.post("/api/v1/statuses/%s/favourite" % st["id"])
    US.post("/api/v1/statuses/%s/bookmark" % st["id"])
    US.post("/api/v1/polls/%s/votes" % s["poll_id"], {"choices[]": ["0"]})
    dm = US.request("POST", "/api/v1/statuses", json_body={"status": "@upadmin private hello", "visibility": "direct"}).json
    s["dm_id"] = dm["id"]
    lst = US.request("POST", "/api/v1/lists", json_body={"title": "uplist"}).json
    US.request("POST", "/api/v1/lists/%s/accounts" % lst["id"], json_body={"account_ids": [me["id"]]})
    s["list_id"] = lst["id"]
    flt = US.request("POST", "/api/v2/filters", json_body={"title": "upfilter", "context": ["home"], "keywords_attributes": [{"keyword": "brocoli"}]}).json
    s["filter_id"] = flt["id"]
    # 2FA for the user, a web session for both
    s["totp"], s["codes"] = enable_totp(US, s["user_pw"])
    check("upstream: user has 2FA", s["totp"] and len(s["codes"]) >= 5, s["totp"])
    W = Client(BASE)
    W.sign_in(address("upadmin"), s["admin_pw"])
    check("upstream: web session works", W.get("/settings/profile", token=False, follow=False).status == 200)
    s["admin_cookies"] = save_cookies(W)
    # federation with A
    r = US.get("/api/v2/search?q=admin@%s&resolve=true&type=accounts" % A_HOST)
    a_acct = (r.json or {}).get("accounts") or []
    check("upstream: resolves A's admin", a_acct, r)
    if a_acct:
        s["a_admin_on_up"] = a_acct[0]["id"]
        check("upstream: user follows A's admin", US.post("/api/v1/accounts/%s/follow" % a_acct[0]["id"]).status == 200)
    ADM_A = Client(A_BASE, token("admin"))
    r = ADM_A.get("/api/v2/search?q=upadmin@%s&resolve=true&type=accounts" % UP_HOST)
    up_on_a = (r.json or {}).get("accounts") or []
    check("A: resolves upstream's admin", up_on_a, r)
    if up_on_a:
        s["up_admin_on_a"] = up_on_a[0]["id"]
        check("A: follows upstream's admin", ADM_A.post("/api/v1/accounts/%s/follow" % up_on_a[0]["id"]).status == 200)
    # a scheduled status that comes due after the switch
    from datetime import datetime, timedelta, timezone
    at = (datetime.now(timezone.utc) + timedelta(minutes=25)).strftime("%Y-%m-%dT%H:%M:%S.000Z")
    r = AD.request("POST", "/api/v1/statuses", json_body={"status": "scheduled by upstream", "scheduled_at": at})
    s["scheduled_id"] = r.json["id"] if r.status == 200 else None
    check("upstream: scheduled status", s["scheduled_id"], r)
    json.dump(s, open(STATE, "w"))
    summary()
    sys.exit()

if MODE == "schedule":
    from datetime import datetime, timedelta, timezone
    s = json.load(open(STATE))
    AD = Client(BASE, s["admin_token"])
    due = datetime.now(timezone.utc) + timedelta(minutes=int(sys.argv[3]))
    s["scheduled_text"] = "scheduled by %s %s" % (sys.argv[2], secrets.token_hex(3))
    r = AD.request("POST", "/api/v1/statuses", json_body={"status": s["scheduled_text"], "scheduled_at": due.strftime("%Y-%m-%dT%H:%M:%S.000Z")})
    check(sys.argv[2] + ": scheduled status", r.status == 200 and r.json.get("scheduled_at"), r)
    s["scheduled_id"], s["scheduled_due"] = r.json.get("id"), due.timestamp()
    json.dump(s, open(STATE, "w"))
    summary()
    sys.exit()

# verify
s = json.load(open(STATE))
WHO = sys.argv[2] if len(sys.argv) > 2 else "now"
AD, US = Client(BASE, s["admin_token"]), Client(BASE, s["user_token"])
me = AD.get("/api/v1/accounts/verify_credentials")
check(WHO + ": old admin token works", me.status == 200 and me.json["id"] == s["admin_id"], me)
you = US.get("/api/v1/accounts/verify_credentials")
check(WHO + ": old user token works", you.status == 200 and you.json["id"] == s["user_id"], you)
W = Client(BASE)
load_cookies(W, s["admin_cookies"])
r = W.get("/settings/profile", token=False, follow=False)
check(WHO + ": old web session still signed in", r.status == 200, (r.status, r.header("Location")))
P = Client(BASE)
check(WHO + ": admin password sign-in", P.sign_in(address("upadmin"), s["admin_pw"]).status == 302)
T = Client(BASE)
r = T.sign_in(address("upuser"), s["user_pw"])
check(WHO + ": 2FA asked", r.status == 200 and "otp_attempt" in r.text, r.status)
time.sleep(1)
r = T.request("POST", "/auth/sign_in", data={"authenticity_token": T.form_token(r.text), "user[otp_attempt]": totp(s["totp"])}, token=False, follow=False)
check(WHO + ": TOTP made upstream accepted", r.status == 302, (r.status, r.text[:200]))
st = AD.get("/api/v1/statuses/" + s["status_id"]).json
check(WHO + ": old status", st and st["content"].find("upstream post") >= 0 and st["media_attachments"], st)
img = Client(BASE).get(s["media_url"], token=False)
check(WHO + ": old media served", img.status == 200 and img.header("Content-Type") == "image/jpeg", img.status)
av = Client(BASE).get(s["avatar"], token=False)
check(WHO + ": old avatar served", av.status == 200, av.status)
check(WHO + ": favourite kept", st and st["favourites_count"] == 1)
check(WHO + ": pin kept", any(x["id"] == s["status_id"] for x in Client(BASE).get("/api/v1/accounts/%s/statuses?pinned=true" % s["admin_id"]).json))
check(WHO + ": bookmark kept", any(x["id"] == s["status_id"] for x in US.get("/api/v1/bookmarks").json))
poll = US.get("/api/v1/polls/" + s["poll_id"]).json
check(WHO + ": poll vote kept", poll and poll["voted"] and poll["own_votes"] == [0], poll)
# Each run adds posts above it: look through the first 200.
home, max_id = [], ""
for _ in range(5):
    page = US.get("/api/v1/timelines/home?limit=40" + max_id).json or []
    home += page
    if not page:
        break
    max_id = "&max_id=" + page[-1]["id"]
check(WHO + ": home feed kept", any(x["id"] == s["status_id"] for x in home), len(home))
check(WHO + ": list kept", any(x["id"] == s["status_id"] for x in US.get("/api/v1/timelines/list/" + s["list_id"]).json))
check(WHO + ": filter kept", any(f["id"] == s["filter_id"] for f in US.get("/api/v2/filters").json))
conv = US.get("/api/v1/conversations").json
check(WHO + ": DM conversation kept", any(c["last_status"] and c["last_status"]["id"] == s["dm_id"] for c in conv), conv)
# The admin doesn't follow the user: by the default policy the DM is filtered, a notification request.
reqs = AD.get("/api/v1/notifications/requests").json
check(WHO + ": filtered DM kept as a notification request", any(q["account"]["id"] == s["user_id"] for q in reqs or []), reqs)
notes = AD.get("/api/v1/notifications").json
check(WHO + ": notifications kept", {"favourite", "follow"} <= {n["type"] for n in notes}, [n["type"] for n in notes])
if s.get("scheduled_text") and time.time() > s["scheduled_due"] + 60:
    mine = AD.get("/api/v1/accounts/%s/statuses" % s["admin_id"]).json
    check(WHO + ": due scheduled status published", any(s["scheduled_text"] in x["content"] for x in mine), [x["content"][:60] for x in mine[:5]])
    check(WHO + ": scheduled status no longer pending", all(x["id"] != s["scheduled_id"] for x in AD.get("/api/v1/scheduled_statuses").json))
admin_view = AD.get("/api/v1/admin/accounts/" + s["user_id"])
check(WHO + ": admin API", admin_view.status == 200 and admin_view.json["email"] == address("upuser"), admin_view)
# write something new here, for the next version to read
media = AD.post("/api/v2/media", {"description": WHO + " image"}, files={"file": ("plain.jpg", open(M + "/plain.jpg", "rb").read(), "image/jpeg")})
check(WHO + ": upload", media.status in (200, 202), media)
mid = media.json["id"]
m = wait_for(lambda: AD.get("/api/v1/media/" + mid).json.get("url"), 120)
new = AD.post("/api/v1/statuses", {"status": "posted on %s #crossver" % WHO, "media_ids[]": mid})
check(WHO + ": post with media", new.status == 200, new)
US.post("/api/v1/statuses/%s/favourite" % new.json["id"])
s.setdefault("written", []).append({"who": WHO, "id": new.json["id"], "media": new.json["media_attachments"][0]["url"]})
for w in s["written"][:-1]:
    old = AD.get("/api/v1/statuses/" + w["id"])
    check("%s: reads what %s posted" % (WHO, w["who"]), old.status == 200 and Client(BASE).get(w["media"], token=False).status == 200, old)
# federation with A, both ways
if s.get("up_admin_on_a"):
    ADM_A = Client(A_BASE, token("admin"))
    got = wait_for(lambda: any("posted on %s" % WHO in x["content"] for x in ADM_A.get("/api/v1/accounts/%s/statuses" % s["up_admin_on_a"]).json), 90, 5)
    check(WHO + ": A receives the new post", got)
    a_post = ADM_A.post("/api/v1/statuses", {"status": "A to %s %s" % (WHO, secrets.token_hex(3))}).json
    got = wait_for(lambda: any(x["uri"] == a_post["uri"] for x in US.get("/api/v1/timelines/home").json), 90, 5)
    check(WHO + ": A's post reaches the user's home", got)
json.dump(s, open(STATE, "w"))
summary()
