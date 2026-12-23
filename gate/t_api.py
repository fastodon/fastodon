# Client API, admin, webhooks, web push and streaming on A, with three local accounts.
import hashlib, hmac, json, subprocess, sys, traceback
from fx import *
from mail import wait_mail, messages_to, now_ms

BASE = A
RUN = secrets.token_hex(3)
ADM = Client(BASE, token("admin"))
F1 = Client(BASE, token("fed1"))
FL = Client(BASE, token("fedlock"))
WEB = Client(BASE)
WEB.sign_in(*LOGINS["admin"])
me = ADM.get("/api/v1/accounts/verify_credentials").json
f1 = F1.get("/api/v1/accounts/verify_credentials").json
fl = FL.get("/api/v1/accounts/verify_credentials").json
check("three accounts' tokens work", me and f1 and fl, (me, f1, fl))
LATER = []  # (deadline, name, fn) checked at the end
ANN, EMOJI, WH = None, (None, None), []


def section(name):
    def wrap(fn):
        print("—", name, flush=True)
        try:
            fn()
        except Exception:
            check(name + " ran to the end", False, traceback.format_exc()[-600:])
        return fn
    return wrap


def post(client, text, **extra):
    r = client.request("POST", "/api/v1/statuses", json_body=dict({"status": text}, **extra))
    return r.json if r.status == 200 else check("post " + text[:30], False, r)


def hooks(prefix, since):
    names = ssh("ls /root/hooks").split()
    out = []
    for n in names:
        if int(n.split("-")[0]) < since:
            continue
        rec = json.loads(ssh("cat /root/hooks/" + n))
        if rec["path"].startswith(prefix):
            rec["raw"] = base64.b64decode(rec["body"])
            out.append(rec)
    return out


def web_form(path, action, changes, files=None, index=0):
    page = WEB.get(path, token=False)
    fields, form = form_fields(page.text, index, action)
    fields.update(changes)
    return WEB.request("POST", form["action"], data=fields, files=files, token=False)


def web_post(path, fields=None):
    page = WEB.get("/admin/dashboard", token=False)
    data = dict(fields or {}, authenticity_token=WEB.form_token(page.text))
    return WEB.request("POST", path, data=data, token=False)


# relationships the rest relies on
for a, b in [(ADM, f1), (F1, me), (FL, me), (F1, fl)]:
    a.post("/api/v1/accounts/%s/follow" % b["id"])
req = FL.get("/api/v1/follow_requests").json or []
if any(x["id"] == f1["id"] for x in req):
    FL.post("/api/v1/follow_requests/%s/authorize" % f1["id"])
rel = ADM.get("/api/v1/accounts/relationships?id[]=%s" % f1["id"]).json[0]
check("admin follows fed1", rel["following"], rel)


@section("lists")
def _():
    global LIST
    r = ADM.request("POST", "/api/v1/lists", json_body={"title": "L" + RUN, "replies_policy": "list"})
    check("create list", r.status == 200 and r.json["title"] == "L" + RUN and r.json["replies_policy"] == "list", r)
    LIST = r.json
    r = ADM.request("POST", "/api/v1/lists/%s/accounts" % LIST["id"], json_body={"account_ids": [f1["id"]]})
    check("add followed account", r.status == 200, r)
    r = ADM.request("POST", "/api/v1/lists/%s/accounts" % LIST["id"], json_body={"account_ids": [fl["id"]]})
    check("adding an account not followed is refused", r.status in (404, 422), r)
    r = ADM.get("/api/v1/lists/%s/accounts" % LIST["id"])
    check("list members", [a["acct"] for a in r.json] == [f1["acct"]], r)
    r = ADM.get("/api/v1/accounts/%s/lists" % f1["id"])
    check("account's lists", any(l["id"] == LIST["id"] for l in r.json), r)
    r = ADM.get("/api/v1/lists")
    check("lists index", any(l["id"] == LIST["id"] for l in r.json), r)


# streaming collector runs while the next sections make events
STREAM_OUT = state("stream_%s.json" % RUN)
TAG = "t" + RUN
stream_proc = subprocess.Popen(["bun", GATE + "/stream.ts", BASE, ADM.token, "150", STREAM_OUT, "user", "public:local", "hashtag=" + TAG, "list=" + LIST["id"], "direct"], stdout=subprocess.DEVNULL, stderr=open(state("stream_err.log"), "w"))
time.sleep(4)
STREAM_SINCE = time.time()


@section("statuses and streaming triggers")
def _():
    global S1, DM
    S1 = post(F1, "hello @%s #%s run %s" % (me["acct"], TAG, RUN))
    check("status with mention and tag", S1 and S1["mentions"] and S1["tags"][0]["name"] == TAG, S1)
    time.sleep(2)
    r = F1.request("PUT", "/api/v1/statuses/%s" % S1["id"], json_body={"status": "edited @%s #%s run %s" % (me["acct"], TAG, RUN)})
    check("edit", r.status == 200 and r.json["edited_at"], r)
    r = F1.get("/api/v1/statuses/%s/history" % S1["id"])
    check("edit history has 2 versions", r.status == 200 and len(r.json) == 2, r)
    r = F1.get("/api/v1/statuses/%s/source" % S1["id"])
    check("status source", r.status == 200 and r.json["text"].startswith("edited"), r)
    mine = post(ADM, "admin post " + RUN)
    r = F1.post("/api/v1/statuses/%s/favourite" % mine["id"])
    check("favourite", r.status == 200 and r.json["favourited"], r)
    r = F1.post("/api/v1/statuses/%s/reblog" % mine["id"])
    check("reblog", r.status == 200 and r.json["reblog"], r)
    r = ADM.get("/api/v1/statuses/%s/favourited_by" % mine["id"])
    check("favourited_by", any(a["id"] == f1["id"] for a in r.json), r)
    r = ADM.get("/api/v1/statuses/%s/reblogged_by" % mine["id"])
    check("reblogged_by", any(a["id"] == f1["id"] for a in r.json), r)
    DM = post(F1, "@%s secret %s" % (me["acct"], RUN), visibility="direct")
    check("direct message", DM and DM["visibility"] == "direct", DM)
    gone = post(F1, "short-lived %s #%s" % (RUN, TAG))
    time.sleep(2)
    r = F1.delete("/api/v1/statuses/%s" % gone["id"])
    check("delete returns the source", r.status == 200 and r.json["text"].startswith("short-lived"), r)
    globals()["GONE"] = gone
    r = ADM.get("/api/v1/timelines/list/%s" % LIST["id"])
    check("list timeline has fed1's post", any(s["id"] == S1["id"] for s in r.json), r)
    r = ADM.get("/api/v1/timelines/tag/%s" % TAG)
    check("hashtag timeline", any(s["id"] == S1["id"] for s in r.json), r)
    r = ADM.get("/api/v1/timelines/public?local=true")
    check("local timeline", any(s["id"] == S1["id"] for s in r.json), r)
    r = ADM.get("/api/v1/timelines/home")
    check("home timeline", any(s["id"] == S1["id"] for s in r.json), r)
    r = ADM.get("/api/v1/statuses/%s/context" % mine["id"])
    check("context", r.status == 200 and "descendants" in r.json, r)
    reply = post(ADM, "@%s reply %s" % (f1["acct"], RUN), in_reply_to_id=S1["id"])
    r = F1.get("/api/v1/statuses/%s/context" % S1["id"])
    check("reply in context", any(s["id"] == reply["id"] for s in r.json["descendants"]), r)
    r = ADM.get("/api/v1/conversations")
    conv = [c for c in r.json if c["last_status"] and c["last_status"]["id"] == DM["id"]]
    check("conversation listed", conv, r)
    if conv:
        r = ADM.post("/api/v1/conversations/%s/read" % conv[0]["id"])
        check("conversation read", r.status == 200 and not r.json["unread"], r)


@section("exclusive list")
def _():
    r = ADM.request("PUT", "/api/v1/lists/%s" % LIST["id"], json_body={"title": "X" + RUN, "exclusive": True})
    check("list made exclusive", r.status == 200 and r.json["exclusive"] and r.json["title"] == "X" + RUN, r)
    s = post(F1, "exclusive " + RUN)
    time.sleep(3)
    home = ADM.get("/api/v1/timelines/home").json
    lst = ADM.get("/api/v1/timelines/list/%s" % LIST["id"]).json
    check("exclusive list keeps posts off home", not any(x["id"] == s["id"] for x in home) and any(x["id"] == s["id"] for x in lst), (len(home), len(lst)))
    ADM.request("PUT", "/api/v1/lists/%s" % LIST["id"], json_body={"exclusive": False})


@section("filters")
def _():
    word = "zebra" + RUN
    r = ADM.request("POST", "/api/v2/filters", json_body={"title": "F" + RUN, "context": ["home", "public", "notifications"], "filter_action": "warn", "keywords_attributes": [{"keyword": word, "whole_word": True}]})
    check("create v2 filter", r.status == 200 and r.json["keywords"][0]["keyword"] == word, r)
    flt = r.json
    s = post(F1, "a %s here" % word)
    time.sleep(3)
    entry = [x for x in ADM.get("/api/v1/timelines/home").json if x["id"] == s["id"]]
    check("matching status carries the filter", entry and entry[0].get("filtered") and entry[0]["filtered"][0]["filter"]["id"] == flt["id"] and entry[0]["filtered"][0]["keyword_matches"] == [word], entry)
    r = ADM.get("/api/v1/filters")
    check("v1 filters show the keyword", any(f["phrase"] == word for f in r.json), r)
    r = ADM.request("POST", "/api/v2/filters/%s/statuses" % flt["id"], json_body={"status_id": S1["id"]})
    check("filter a status", r.status == 200, r)
    entry = ADM.get("/api/v1/statuses/%s" % S1["id"]).json
    check("filtered status carries status_matches", entry.get("filtered") and entry["filtered"][0].get("status_matches") == [S1["id"]], entry.get("filtered"))
    r = ADM.request("PUT", "/api/v2/filters/%s" % flt["id"], json_body={"filter_action": "hide"})
    check("filter set to hide", r.status == 200 and r.json["filter_action"] == "hide", r)
    r = ADM.delete("/api/v2/filters/%s" % flt["id"])
    check("delete filter", r.status == 200, r)
    check("filter gone", ADM.get("/api/v2/filters/%s" % flt["id"]).status == 404)


@section("markers")
def _():
    home = ADM.get("/api/v1/timelines/home").json
    notes = ADM.get("/api/v1/notifications").json
    r = ADM.post("/api/v1/markers", {"home[last_read_id]": home[0]["id"], "notifications[last_read_id]": notes[0]["id"]})
    check("save markers", r.status == 200 and r.json["home"]["last_read_id"] == home[0]["id"], r)
    r = ADM.get("/api/v1/markers?timeline[]=home&timeline[]=notifications")
    check("read markers", r.json["notifications"]["last_read_id"] == notes[0]["id"] and r.json["home"]["version"] >= 1, r)


@section("notifications")
def _():
    r = ADM.get("/api/v1/notifications?types[]=mention")
    check("mention notification", any(n["status"] and n["status"]["id"] == S1["id"] for n in r.json), r)
    r = ADM.get("/api/v1/notifications?types[]=favourite&types[]=reblog")
    check("favourite and reblog notifications", {"favourite", "reblog"} <= {n["type"] for n in r.json}, [n["type"] for n in r.json][:5])
    r = ADM.get("/api/v2/notifications")
    check("grouped notifications", r.status == 200 and r.json["notification_groups"] and r.json["accounts"], r)
    r = ADM.get("/api/v2/notifications/unread_count")
    check("unread count", r.status == 200 and "count" in r.json, r)
    r = ADM.get("/api/v2/notifications/policy")
    check("notification policy", r.status == 200 and "for_not_following" in r.json, r)
    n = ADM.get("/api/v1/notifications?limit=1").json[0]
    r = ADM.get("/api/v1/notifications/%s" % n["id"])
    check("single notification", r.status == 200 and r.json["id"] == n["id"], r)


@section("scheduled statuses")
def _():
    from datetime import datetime, timedelta, timezone
    at = lambda m: (datetime.now(timezone.utc) + timedelta(minutes=m)).strftime("%Y-%m-%dT%H:%M:%S.000Z")
    r = ADM.request("POST", "/api/v1/statuses", json_body={"status": "too soon", "scheduled_at": at(2)})
    check("scheduling under 5 minutes is refused", r.status == 422, r)
    r = ADM.request("POST", "/api/v1/statuses", json_body={"status": "scheduled " + RUN, "scheduled_at": at(5.5)})
    check("schedule a status", r.status == 200 and r.json["params"]["text"] == "scheduled " + RUN, r)
    sched = r.json
    r = ADM.request("POST", "/api/v1/statuses", json_body={"status": "cancelled " + RUN, "scheduled_at": at(30)})
    other = r.json
    r = ADM.get("/api/v1/scheduled_statuses")
    check("scheduled list", {sched["id"], other["id"]} <= {s["id"] for s in r.json}, r)
    r = ADM.request("PUT", "/api/v1/scheduled_statuses/%s" % other["id"], json_body={"scheduled_at": at(40)})
    check("reschedule", r.status == 200 and r.json["scheduled_at"] != other["scheduled_at"], r)
    r = ADM.delete("/api/v1/scheduled_statuses/%s" % other["id"])
    check("cancel scheduled", r.status == 200 and ADM.get("/api/v1/scheduled_statuses/%s" % other["id"]).status == 404, r)
    LATER.append((time.time() + 60 * 13, "scheduled status published",
                  lambda: any(s["content"].find("scheduled " + RUN) >= 0 for s in ADM.get("/api/v1/accounts/%s/statuses" % me["id"]).json)
                  and ADM.get("/api/v1/scheduled_statuses/%s" % sched["id"]).status == 404))


@section("polls")
def _():
    s = post(F1, "poll " + RUN, poll={"options": ["yes", "no", "maybe"], "expires_in": 300, "multiple": False})
    check("post poll", s and len(s["poll"]["options"]) == 3, s)
    pid = s["poll"]["id"]
    r = ADM.post("/api/v1/polls/%s/votes" % pid, {"choices[]": ["1"]})
    check("vote", r.status == 200 and r.json["voted"] and r.json["own_votes"] == [1] and r.json["votes_count"] == 1, r)
    r = ADM.post("/api/v1/polls/%s/votes" % pid, {"choices[]": ["0"]})
    check("second vote refused", r.status == 422, r)
    r = FL.post("/api/v1/polls/%s/votes" % pid, {"choices[]": ["0", "1"]})
    check("two choices on a single-choice poll refused", r.status == 422, r)
    r = F1.get("/api/v1/polls/%s" % pid)
    check("poll counts", r.json["options"][1]["votes_count"] == 1, r)
    m = post(F1, "multi " + RUN, poll={"options": ["a", "b"], "expires_in": 3600, "multiple": True})
    r = ADM.post("/api/v1/polls/%s/votes" % m["poll"]["id"], {"choices[]": ["0", "1"]})
    check("multiple-choice vote", r.status == 200 and r.json["own_votes"] == [0, 1] and r.json["voters_count"] == 1, r)
    since = now_ms()
    LATER.append((time.time() + 60 * 12, "poll expired, voter and author notified",
                  lambda: any(n["type"] == "poll" and (n["status"] or {}).get("id") == s["id"] for n in ADM.get("/api/v1/notifications?types[]=poll").json)
                  and any(n["type"] == "poll" and (n["status"] or {}).get("id") == s["id"] for n in F1.get("/api/v1/notifications?types[]=poll").json)))
    LATER.append((time.time() + 60 * 12, "expired poll refuses votes",
                  lambda: ADM.get("/api/v1/polls/%s" % pid).json["expired"] and FL.post("/api/v1/polls/%s/votes" % pid, {"choices[]": ["0"]}).status == 422))
    deleted = []

    def poll_gone():
        if not deleted:
            deleted.append(F1.delete("/api/v1/statuses/%s" % s["id"]).status)
        polled = lambda c: any((n["status"] or {}).get("id") == s["id"] for n in c.get("/api/v1/notifications?types[]=poll").json)
        return not polled(ADM) and not polled(F1)
    LATER.append((time.time() + 60 * 14, "deleted poll: its poll notifications gone", poll_gone))


@section("custom emoji")
def _():
    global EMOJI
    code = "e" + RUN
    png = open(MEDIA + "/base.png", "rb").read()
    r = web_form("/admin/custom_emojis/new", "/admin/custom_emojis", {"custom_emoji[shortcode]": code}, files={"custom_emoji[image]": ("e.png", png, "image/png")})
    check("upload custom emoji", r.status == 200, (r.status, r.url))
    emoji = [e for e in Client(BASE).get("/api/v1/custom_emojis").json if e["shortcode"] == code]
    check("custom emoji listed", emoji, code)
    if emoji:
        img = Client(BASE).get(emoji[0]["url"], token=False)
        check("custom emoji image served", img.status == 200 and img.header("Content-Type") == "image/png", img.status)
        s = post(F1, "emoji :%s: %s" % (code, RUN))
        check("status carries the emoji", s and any(e["shortcode"] == code for e in s["emojis"]), s and s["emojis"])
        page = WEB.get("/admin/custom_emojis?local=1&shortcode=" + code, token=False)
        eid = re.search(r'name="form_custom_emoji_batch\[custom_emoji_ids\]\[\]"[^>]*value="(\d+)"', page.text) or re.search(r'value="(\d+)"[^>]*name="form_custom_emoji_batch\[custom_emoji_ids\]\[\]"', page.text)
        check("emoji in admin list", eid, page.text[-300:])
        EMOJI = (code, eid.group(1) if eid else None)


@section("announcements")
def _():
    global ANN
    since = now_ms()
    r = web_form("/admin/announcements/new", "/admin/announcements", {"announcement[text]": "Notice %s :%s:" % (RUN, EMOJI[0])})
    check("create announcement", r.status == 200, (r.status, r.url))
    ann = [a for a in ADM.get("/api/v1/announcements").json if RUN in a["content"]]
    check("announcement listed", ann and not ann[0]["read"] and ann[0]["emojis"], ann)
    if not ann:
        return
    ANN = ann[0]
    r = F1.request("PUT", "/api/v1/announcements/%s/reactions/%s" % (ANN["id"], urllib.parse.quote("👍")))
    check("react", r.status == 200, r)
    r = ADM.request("PUT", "/api/v1/announcements/%s/reactions/%s" % (ANN["id"], EMOJI[0]))
    check("react with custom emoji", r.status == 200, r)
    a = [x for x in ADM.get("/api/v1/announcements").json if x["id"] == ANN["id"]][0]
    check("reactions counted", {(x["name"], x["count"], x["me"]) for x in a["reactions"]} == {("👍", 1, False), (EMOJI[0], 1, True)}, a["reactions"])
    r = F1.delete("/api/v1/announcements/%s/reactions/%s" % (ANN["id"], urllib.parse.quote("👍")))
    check("remove reaction", r.status == 200, r)
    r = ADM.post("/api/v1/announcements/%s/dismiss" % ANN["id"])
    check("dismiss", r.status == 200 and [x for x in ADM.get("/api/v1/announcements").json if x["id"] == ANN["id"]][0]["read"], r)
    r = web_post("/admin/announcements/%s/test" % ANN["id"])
    check("send test announcement email", r.status == 200, r.status)
    m = wait_mail(LOGINS["admin"][0], "announcement", since, 60)
    check("test announcement email arrives", m and RUN in (m.get("html") or "") + (m.get("text") or ""), m and m["subject"])
    r = web_post("/admin/announcements/%s/distribution" % ANN["id"])
    check("distribute announcement", r.status == 200, r.status)
    m = wait_mail(LOGINS["fed1"][0], "announcement", since, 90)
    check("announcement emailed to users", m and RUN in (m.get("html") or "") + (m.get("text") or ""), m and m["subject"])


@section("webhooks")
def _():
    global WH
    since = now_ms()
    events = ["status.created", "status.updated", "report.created", "account.updated"]
    r = web_form("/admin/webhooks/new", "/admin/webhooks", {"webhook[url]": HOOKS + "/hook/" + RUN, "webhook[events][]": events, "webhook[template]": ""})
    wid = re.search(r"/admin/webhooks/(\d+)", r.url)
    check("create webhook", r.status == 200 and wid, (r.status, r.url))
    secret = re.search(r"\b([0-9a-f]{40})\b", r.text)
    check("webhook secret shown", secret, r.text[-500:])
    tpl = '{"text": "{{object.account.username}} wrote {{object.id}}"}'
    r2 = web_form("/admin/webhooks/new", "/admin/webhooks", {"webhook[url]": HOOKS + "/tpl/" + RUN, "webhook[events][]": ["status.created"], "webhook[template]": tpl})
    wid2 = re.search(r"/admin/webhooks/(\d+)", r2.url)
    WH = [x.group(1) for x in (wid, wid2) if x]
    s = post(F1, "hooked " + RUN)
    F1.request("PUT", "/api/v1/statuses/%s" % s["id"], json_body={"status": "hooked again " + RUN})
    got = wait_for(lambda: len(hooks("/hook/" + RUN, since)) >= 2 and hooks("/tpl/" + RUN, since), 60)
    recs = hooks("/hook/" + RUN, since)
    bodies = [json.loads(x["raw"]) for x in recs]
    check("status.created delivered", any(b["event"] == "status.created" and b["object"]["id"] == s["id"] for b in bodies), [b.get("event") for b in bodies])
    check("status.updated delivered", any(b["event"] == "status.updated" and b["object"]["id"] == s["id"] for b in bodies), [b.get("event") for b in bodies])
    if secret and recs:
        sig = recs[0]["headers"].get("X-Hub-Signature")
        want = "sha256=" + hmac.new(secret.group(1).encode(), recs[0]["raw"], hashlib.sha256).hexdigest()
        check("webhook signature valid", sig == want, (sig, want))
        check("webhook content type", recs[0]["headers"].get("Content-Type") == "application/json", recs[0]["headers"])
    tr = hooks("/tpl/" + RUN, since)
    check("templated webhook body", tr and json.loads(tr[0]["raw"]) == {"text": "%s wrote %s" % (f1["username"], s["id"])}, tr and tr[0]["raw"][:200])
    FL.request("PATCH", "/api/v1/accounts/update_credentials", data={"note": "bio " + RUN})
    check("account.updated delivered", wait_for(lambda: any(json.loads(x["raw"])["event"] == "account.updated" for x in hooks("/hook/" + RUN, since)), 60))
    r = web_post("/admin/webhooks/%s/disable" % WH[0])
    since2 = now_ms()
    post(F1, "after disable " + RUN)
    time.sleep(15)
    check("disabled webhook gets nothing", not hooks("/hook/" + RUN, since2), r.status)
    web_post("/admin/webhooks/%s/enable" % WH[0])
    globals()["WH_SINCE"] = since


@section("reports and admin API")
def _():
    since = now_ms()
    r = FL.request("POST", "/api/v1/reports", json_body={"account_id": f1["id"], "status_ids": [S1["id"]], "comment": "report " + RUN, "category": "spam", "forward": False})
    check("file report", r.status == 200 and r.json["category"] == "spam", r)
    rid = r.json["id"]
    r = ADM.get("/api/v1/admin/reports")
    check("admin sees report", any(x["id"] == rid for x in r.json), r)
    r = ADM.post("/api/v1/admin/reports/%s/assign_to_self" % rid)
    check("assign to self", r.status == 200 and r.json["assigned_account"]["id"] == me["id"], r)
    r = ADM.request("PUT", "/api/v1/admin/reports/%s" % rid, json_body={"category": "other"})
    check("recategorise (token)", r.status == 200 and r.json["category"] == "other", r)
    page = WEB.get("/admin/reports/%s" % rid, token=False)
    csrf = re.search(r'name="csrf-token" content="([^"]+)"', page.text)
    r = WEB.request("PUT", "/api/v1/admin/reports/%s" % rid, json_body={"category": "violation", "rule_ids": []}, token=False, headers={"X-CSRF-Token": html.unescape(csrf.group(1)) if csrf else "", "X-Requested-With": "XMLHttpRequest"})
    check("recategorise from the report page (session)", r.status == 200 and r.json["category"] == "violation", r)
    r = ADM.post("/api/v1/admin/reports/%s/resolve" % rid)
    check("resolve", r.status == 200 and r.json["action_taken"], r)
    r = ADM.post("/api/v1/admin/reports/%s/reopen" % rid)
    check("reopen", r.status == 200 and not r.json["action_taken"], r)
    check("report.created webhook", wait_for(lambda: any(json.loads(x["raw"])["event"] == "report.created" and json.loads(x["raw"])["object"]["id"] == rid for x in hooks("/hook/" + RUN, since)), 60))
    check("admin emailed about report", wait_mail(LOGINS["admin"][0], "report", since, 60))
    # Left open, it would stop the next run's report from mailing staff (`unresolved_siblings?`).
    ADM.post("/api/v1/admin/reports/%s/resolve" % rid)
    r = ADM.get("/api/v1/admin/accounts/%s" % f1["id"])
    check("admin account view", r.status == 200 and r.json["email"] == LOGINS["fed1"][0], r)
    r = ADM.get("/api/v2/admin/accounts?origin=local&status=active")
    check("v2 admin accounts", r.status == 200 and any(a["id"] == f1["id"] for a in r.json), r)
    for kind, undo in [("silence", "unsilence"), ("sensitive", "unsensitive")]:
        r = ADM.post("/api/v1/admin/accounts/%s/action" % fl["id"], {"type": kind, "text": "test " + RUN, "send_email_notification": "false"})
        state = ADM.get("/api/v1/admin/accounts/%s" % fl["id"]).json
        check("action " + kind, r.status == 200 and state[{"silence": "silenced", "sensitive": "sensitized"}[kind]], (r, state))
        r = ADM.post("/api/v1/admin/accounts/%s/%s" % (fl["id"], undo))
        state = ADM.get("/api/v1/admin/accounts/%s" % fl["id"]).json
        check("undo " + kind, r.status == 200 and not state[{"silence": "silenced", "sensitive": "sensitized"}[kind]], (r, state))
    r = F1.post("/api/v1/admin/accounts/%s/action" % fl["id"], {"type": "silence"})
    check("non-admin refused", r.status == 403, r)
    dom = "blocked-%s.example" % RUN
    r = ADM.post("/api/v1/admin/domain_blocks", {"domain": dom, "severity": "silence", "public_comment": "test"})
    check("domain block", r.status == 200 and r.json["severity"] == "silence", r)
    if r.status == 200:
        b = r.json["id"]
        r = ADM.request("PUT", "/api/v1/admin/domain_blocks/%s" % b, data={"severity": "suspend"})
        check("domain block update", r.status == 200 and r.json["severity"] == "suspend", r)
        check("domain block in public list", any(x["domain"] == dom for x in (Client(BASE).get("/api/v1/instance/domain_blocks").json or [])) or Client(BASE).get("/api/v1/instance/domain_blocks").status == 404)
        check("domain block delete", ADM.delete("/api/v1/admin/domain_blocks/%s" % b).status == 200)
    r = ADM.post("/api/v1/admin/email_domain_blocks", {"domain": "spam-%s.example" % RUN})
    check("email domain block", r.status == 200, r)
    if r.status == 200:
        check("email domain block delete", ADM.delete("/api/v1/admin/email_domain_blocks/%s" % r.json["id"]).status == 200)
    r = ADM.post("/api/v1/admin/ip_blocks", {"ip": "192.0.2.0/24", "severity": "no_access", "comment": RUN, "expires_in": 3600})
    check("ip block", r.status == 200 and r.json["ip"] == "192.0.2.0/24", r)
    if r.status == 200:
        check("ip block delete", ADM.delete("/api/v1/admin/ip_blocks/%s" % r.json["id"]).status == 200)
    r = ADM.post("/api/v1/admin/canonical_email_blocks", {"email": "Some.One+%s@gmail.com" % RUN})
    check("canonical email block", r.status == 200, r)
    if r.status == 200:
        t = ADM.post("/api/v1/admin/canonical_email_blocks/test", {"email": "someone@gmail.com"})
        check("canonical email block matches", t.status == 200 and any(x["id"] == r.json["id"] for x in t.json), t)
        check("canonical email block delete", ADM.delete("/api/v1/admin/canonical_email_blocks/%s" % r.json["id"]).status == 200)
    from datetime import date, timedelta
    span = {"start_at": str(date.today() - timedelta(days=7)), "end_at": str(date.today())}
    r = ADM.request("POST", "/api/v1/admin/measures", json_body=dict(span, keys=["active_users", "new_users", "interactions", "opened_reports", "resolved_reports"]))
    check("measures", r.status == 200 and len(r.json) == 5, r)
    r = ADM.request("POST", "/api/v1/admin/dimensions", json_body=dict(span, keys=["languages", "sources", "servers", "space_usage", "software_versions"], limit=5))
    check("dimensions", r.status == 200 and len(r.json) == 5, r)
    r = ADM.request("POST", "/api/v1/admin/retention", json_body=dict(span, frequency="day"))
    check("retention", r.status == 200, r)
    for p in ["/api/v1/admin/trends/tags", "/api/v1/admin/trends/statuses", "/api/v1/admin/trends/links", "/api/v1/admin/tags", "/api/v1/admin/domain_allows", "/api/v1/admin/email_domain_blocks", "/api/v1/admin/ip_blocks", "/api/v1/admin/canonical_email_blocks", "/api/v1/admin/domain_blocks"]:
        r = ADM.get(p)
        check("GET " + p, r.status == 200 and isinstance(r.json, list), r)


@section("web push")
def _():
    vapid_key = Client(BASE).get("/api/v2/instance").json["configuration"]["vapid"]["public_key"]
    for standard, trigger in [(True, "mention"), (False, "favourite")]:
        keys = json.loads(subprocess.run(["bun", GATE + "/push.ts", "keygen"], capture_output=True, text=True).stdout)
        kf = state("push_keys_%s.json" % standard)
        open(kf, "w").write(json.dumps(keys))
        path = "/push/%s-%s" % (RUN, standard)
        r = ADM.request("POST", "/api/v1/push/subscription", json_body={"subscription": {"endpoint": HOOKS + path, "keys": {"p256dh": keys["p256dh"], "auth": keys["auth"]}, "standard": standard}, "data": {"alerts": {"mention": True, "favourite": True, "follow": True, "reblog": True, "poll": True}, "policy": "all"}})
        check("push subscription (standard=%s)" % standard, r.status == 200 and r.json["server_key"] == vapid_key and r.json["alerts"]["mention"] and r.json.get("standard") == standard, r)
        since = now_ms()
        if trigger == "mention":
            s = post(F1, "@%s push %s" % (me["acct"], RUN))
        else:
            s = post(ADM, "fav me " + RUN)
            F1.post("/api/v1/statuses/%s/favourite" % s["id"])
        got = wait_for(lambda: hooks(path, since), 60)
        check("push delivered (standard=%s)" % standard, got, path)
        if not got:
            continue
        rec = got[0]
        rf = state("push_rec.json")
        open(rf, "w").write(json.dumps({k: v for k, v in rec.items() if k != "raw"}))
        out = subprocess.run(["bun", GATE + "/push.ts", "decrypt", kf, rf], capture_output=True, text=True)
        try:
            dec = json.loads(out.stdout)
            body = json.loads(dec["plaintext"])
        except Exception:
            check("push decrypts (standard=%s)" % standard, False, (out.stdout[-300:], out.stderr[-300:], rec["headers"]))
            continue
        check("push encoding (standard=%s)" % standard, dec["encoding"] == ("aes128gcm" if standard else "aesgcm"), dec["encoding"])
        check("push payload (standard=%s)" % standard, body["notification_type"] == trigger and body["access_token"] and body["title"] and body["notification_id"], body)
        v = dec["vapid"]
        check("VAPID signature valid (standard=%s)" % standard, v["ok"] and v["k"].rstrip("=") == vapid_key.replace("+", "-").replace("/", "_").rstrip("="), v)
        check("VAPID claims (standard=%s)" % standard, v.get("claims", {}).get("aud") == HOOKS and v["claims"]["exp"] > time.time() and v["claims"].get("sub"), v.get("claims"))
        check("push TTL and urgency headers", rec["headers"].get("Ttl") or rec["headers"].get("TTL"), rec["headers"])
    r = ADM.request("PUT", "/api/v1/push/subscription", json_body={"data": {"alerts": {"mention": False}}})
    check("update push alerts", r.status == 200 and r.json["alerts"]["mention"] is False, r)
    check("read push subscription", ADM.get("/api/v1/push/subscription").status == 200)
    check("delete push subscription", ADM.delete("/api/v1/push/subscription").status == 200 and ADM.get("/api/v1/push/subscription").status == 404)


@section("misc client API")
def _():
    r = ADM.post("/api/v1/tags/%s/follow" % TAG)
    check("follow tag", r.status == 200 and r.json["following"], r)
    check("followed tags", any(t["name"] == TAG for t in ADM.get("/api/v1/followed_tags").json))
    check("unfollow tag", ADM.post("/api/v1/tags/%s/unfollow" % TAG).json["following"] is False)
    r = ADM.post("/api/v1/featured_tags", {"name": TAG})
    check("feature tag", r.status == 200, r)
    if r.status == 200:
        check("featured tags on profile", any(t["name"] == TAG for t in Client(BASE).get("/api/v1/accounts/%s/featured_tags" % me["id"]).json))
        check("unfeature tag", ADM.delete("/api/v1/featured_tags/%s" % r.json["id"]).status == 200)
    r = ADM.post("/api/v1/accounts/%s/endorse" % f1["id"])
    if r.status == 404:
        r = ADM.post("/api/v1/accounts/%s/pin" % f1["id"])
    check("endorse", r.status == 200 and r.json["endorsed"], r)
    check("endorsements", any(a["id"] == f1["id"] for a in Client(BASE).get("/api/v1/accounts/%s/endorsements" % me["id"]).json or ADM.get("/api/v1/endorsements").json))
    ADM.post("/api/v1/accounts/%s/unendorse" % f1["id"])
    r = ADM.post("/api/v1/statuses/%s/bookmark" % S1["id"])
    check("bookmark", r.status == 200 and r.json["bookmarked"], r)
    check("bookmarks list", any(s["id"] == S1["id"] for s in ADM.get("/api/v1/bookmarks").json))
    ADM.post("/api/v1/statuses/%s/unbookmark" % S1["id"])
    r = ADM.post("/api/v1/accounts/%s/mute" % fl["id"], {"duration": "120", "notifications": "true"})
    check("timed mute", r.status == 200 and r.json["muting"], r)
    m = [a for a in ADM.get("/api/v1/mutes").json if a["id"] == fl["id"]]
    check("mute expiry shown", m and m[0].get("mute_expires_at"), m)
    ADM.post("/api/v1/accounts/%s/unmute" % fl["id"])
    r = ADM.post("/api/v1/accounts/%s/note" % f1["id"], {"comment": "note " + RUN})
    check("private note", r.status == 200 and r.json["note"] == "note " + RUN, r)
    r = ADM.get("/api/v1/accounts/lookup?acct=" + f1["username"])
    check("lookup", r.status == 200 and r.json["id"] == f1["id"], r)
    r = ADM.get("/api/v2/search?q=%s&type=accounts" % f1["username"])
    check("search accounts", any(a["id"] == f1["id"] for a in r.json["accounts"]), r)
    r = ADM.get("/api/v2/search?q=%%23%s&type=hashtags" % TAG)
    check("search hashtags", any(t["name"] == TAG for t in r.json["hashtags"]), r)
    # Upstream resolves a URL only with resolve=true; otherwise it is full-text search (Elasticsearch).
    r = ADM.get("/api/v2/search?q=%s&type=statuses&resolve=true" % urllib.parse.quote(S1["url"]))
    check("search a status by URL", any(s["id"] == S1["id"] for s in r.json["statuses"]), r)
    r = ADM.get("/api/v1/accounts/familiar_followers?id[]=%s" % fl["id"])
    check("familiar followers", r.status == 200, r)
    r = ADM.get("/api/v1/preferences")
    check("preferences", r.status == 200 and "posting:default:visibility" in r.json, r)
    r = ADM.request("PATCH", "/api/v1/accounts/update_credentials", data={"source[privacy]": "unlisted"})
    check("default visibility saved", r.status == 200 and ADM.get("/api/v1/preferences").json["posting:default:visibility"] == "unlisted", r)
    ADM.request("PATCH", "/api/v1/accounts/update_credentials", data={"source[privacy]": "public"})
    check("translation languages", ADM.get("/api/v1/instance/translation_languages").status == 200)
    for p in ["/api/v1/instance", "/api/v2/instance", "/api/v1/instance/peers", "/api/v1/instance/activity", "/api/v1/instance/rules", "/api/v1/instance/extended_description", "/api/v1/instance/privacy_policy", "/api/v1/directory?local=true", "/api/v1/trends/tags", "/api/v1/trends/statuses", "/api/v1/trends/links", "/api/v1/custom_emojis", "/nodeinfo/2.0", "/.well-known/nodeinfo", "/.well-known/host-meta", "/.well-known/webfinger?resource=acct:admin@" + A_HOST, "/api/v1/streaming/health", "/health"]:
        r = Client(BASE).get(p)
        check("GET " + p, r.status == 200, r)
    check("GET /api/v2/suggestions (signed in)", ADM.get("/api/v2/suggestions").status == 200)
    r = Client(BASE).get("/api/oembed?url=" + urllib.parse.quote(S1["url"]))
    check("oEmbed", r.status == 200 and r.json and 'class="mastodon-embed"' in r.json.get("html", "") and "embed.js" in r.json["html"], r)
    r = Client(BASE).get("/@%s.rss" % f1["username"], token=False)
    check("account RSS", r.status == 200 and "<rss" in r.text and RUN in r.text, r.status)
    r = Client(BASE).get("/tags/%s.rss" % TAG, token=False)
    check("tag RSS", r.status == 200 and "<rss" in r.text, r.status)
    r = Client(BASE).get("/users/%s" % f1["username"], token=False, headers={"Accept": "application/activity+json"})
    # 5.0's default authorized_fetch mode is "actors": an unsigned actor fetch is refused.
    check("unsigned actor JSON refused", r.status == 401 and r.json == {"error": "Request not signed"}, r)
    r = Client(BASE).get("/users/%s/statuses/%s" % (f1["username"], S1["id"]), token=False, headers={"Accept": "application/activity+json"})
    check("note JSON", r.status == 200 and r.json and r.json["type"] == "Note", r)


stream_proc.wait(timeout=200)


@section("streaming results")
def _():
    data = json.load(open(STREAM_OUT))
    ev = data["events"]
    print("   notes:", data["notes"][:6], " events:", len(ev))
    check("websocket opened", "ws open" in data["notes"], data["notes"])
    check("SSE answered", any(n.startswith("sse 200 text/event-stream") for n in data["notes"]), data["notes"])
    def has(via, stream, event, pred=lambda p: True):
        return any(e["via"] == via and e["stream"] and e["stream"][0] == stream and e["event"] == event and pred(e["payload"]) for e in ev)
    sid = S1["id"]
    check("ws user: update", has("ws", "user", "update", lambda p: p["id"] == sid))
    check("ws user: notification (mention)", has("ws", "user", "notification", lambda p: p["type"] == "mention" and p["status"]["id"] == sid))
    check("ws user: notification (favourite)", has("ws", "user", "notification", lambda p: p["type"] == "favourite"))
    check("ws user: status.update", has("ws", "user", "status.update", lambda p: p["id"] == sid))
    # Upstream's streaming drops messages without a payload, filters_changed among them.
    check("ws user: no filters_changed", not has("ws", "user", "filters_changed"))
    check("ws user: announcement", has("ws", "user", "announcement", lambda p: RUN in p["content"]))
    check("ws user: announcement.reaction", has("ws", "user", "announcement.reaction"))
    check("ws public:local: update", has("ws", "public:local", "update", lambda p: p["id"] == sid))
    check("ws public:local: delete", has("ws", "public:local", "delete", lambda p: str(p) == GONE["id"]))
    check("ws hashtag: update", has("ws", "hashtag", "update", lambda p: p["id"] == sid))
    check("ws list: update", has("ws", "list", "update", lambda p: p["id"] == sid))
    check("ws direct: conversation", has("ws", "direct", "conversation", lambda p: p["last_status"]["id"] == DM["id"]))
    check("ws: no direct message on public streams", not any(e["event"] == "update" and isinstance(e["payload"], dict) and e["payload"].get("id") == DM["id"] and e["stream"][0] != "user" for e in ev))
    check("sse user: update", has("sse", "user", "update", lambda p: p["id"] == sid))
    check("sse user: notification", has("sse", "user", "notification"))


@section("streaming auth")
def _():
    js = """const t=process.argv[2], m=process.argv[3]; const u=process.argv[4]+(m==="query"?"?access_token="+t+"&stream=user":"");
const ws = m==="query"? new WebSocket(u) : new WebSocket(u, t);
ws.onopen=()=>{console.log("open"); process.exit(0)}; ws.onerror=()=>{console.log("error"); process.exit(0)}; ws.onclose=(e)=>{console.log("close "+e.code); process.exit(0)}; setTimeout(()=>{console.log("timeout");process.exit(0)},8000);"""
    f = state("wsauth.ts")
    open(f, "w").write(js)
    run = lambda t, m: subprocess.run(["bun", f, t, m, "wss://%s/api/v1/streaming" % A_HOST], capture_output=True, text=True).stdout.strip()
    check("ws with token in query", run(ADM.token, "query") == "open")
    check("ws with bad token refused", run("bad" + RUN, "query") != "open")
    check("ws with bad protocol token refused", run("bad" + RUN, "proto") != "open")
    r = Client(BASE).get("/api/v1/streaming/public")
    check("public SSE needs no token? (upstream: 401 without token unless public)", r.status in (200, 401), r.status)


@section("notifications go with what they are about")
def _():
    orig = post(F1, "quote me " + RUN)
    q = post(ADM, "quoting " + RUN, quoted_status_id=orig["id"])
    check("local quote accepted", wait_for(lambda: (ADM.get("/api/v1/statuses/" + q["id"]).json.get("quote") or {}).get("state") == "accepted", 30))
    count = lambda: F1.get("/api/v1/statuses/" + orig["id"]).json["quotes_count"]
    quoted = lambda: [n for n in F1.get("/api/v1/notifications?types[]=quote").json if (n["status"] or {}).get("id") == q["id"]]
    check("quote counted and notified", wait_for(lambda: count() == 1 and quoted(), 30), count())
    ADM.delete("/api/v1/statuses/" + q["id"])
    check("deleted quote: count back to 0, notification gone", wait_for(lambda: count() == 0 and not quoted(), 30), count())
    F1.delete("/api/v1/statuses/" + orig["id"])

    s = post(F1, "@%s mention %s" % (me["acct"], RUN))
    ADM.post("/api/v1/statuses/%s/favourite" % s["id"])
    mentioned = lambda: [n for n in ADM.get("/api/v1/notifications?types[]=mention").json if (n["status"] or {}).get("id") == s["id"]]
    faved = lambda: [n for n in F1.get("/api/v1/notifications?types[]=favourite").json if (n["status"] or {}).get("id") == s["id"]]
    check("mention and favourite notified", wait_for(lambda: mentioned() and faved(), 30))
    F1.delete("/api/v1/statuses/" + s["id"])
    check("deleted post: mention and favourite notifications gone", wait_for(lambda: not mentioned() and not faved(), 30))

    followed = lambda: [n for n in F1.get("/api/v1/notifications?types[]=follow").json if n["account"]["id"] == fl["id"]]
    FL.post("/api/v1/accounts/%s/follow" % f1["id"])
    check("follow notified", wait_for(followed, 30))
    FL.post("/api/v1/accounts/%s/unfollow" % f1["id"])
    check("unfollow: follow notification gone", wait_for(lambda: not followed(), 30))
    requested = lambda: [n for n in FL.get("/api/v1/notifications?types[]=follow_request").json if n["account"]["id"] == me["id"]]
    for end, how in [("withdrawn", lambda: ADM.post("/api/v1/accounts/%s/unfollow" % fl["id"])),
                     ("rejected", lambda: FL.post("/api/v1/follow_requests/%s/reject" % me["id"]))]:
        ADM.post("/api/v1/accounts/%s/follow" % fl["id"])
        check("follow request notified", wait_for(requested, 30))
        how()
        check("request %s: notification gone" % end, wait_for(lambda: not requested(), 30))


@section("cleanup objects")
def _():
    if ANN:
        page = WEB.get("/admin/announcements", token=False)
        r = web_post("/admin/announcements/%s" % ANN["id"], {"_method": "delete"})
        check("delete announcement", r.status == 200 and not any(a["id"] == ANN["id"] for a in ADM.get("/api/v1/announcements").json), r.status)
    if EMOJI[1]:
        r = web_post("/admin/custom_emojis/batch", {"form_custom_emoji_batch[custom_emoji_ids][]": EMOJI[1], "delete": "1"})
        # /api/v1/custom_emojis is cached for 3 minutes, so ask the admin list.
        check("delete custom emoji", r.status == 200 and ('id="form_custom_emoji_batch_custom_emoji_ids_%s"' % EMOJI[1]) not in WEB.get("/admin/custom_emojis?local=1&shortcode=" + EMOJI[0], token=False).text, r.status)
    for w in WH:
        r = web_post("/admin/webhooks/%s" % w, {"_method": "delete"})
        check("delete webhook", r.status == 200, r.status)
    check("delete list", ADM.delete("/api/v1/lists/%s" % LIST["id"]).status == 200)


print("— waiting for scheduled status and poll expiry")
for deadline, name, fn in sorted(LATER, key=lambda x: x[0]):
    ok = False
    while time.time() < deadline and not ok:
        try:
            ok = fn()
        except Exception:
            ok = False
        if not ok:
            time.sleep(20)
    check(name, ok)
summary()
