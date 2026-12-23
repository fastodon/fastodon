# Federation between instance A and B (single user alice).
import sys
from fx import *

M = MEDIA
A1 = Client("https://" + A_HOST)
AL = Client("https://" + A_HOST)
B = Client("https://" + B_HOST)
A1.sign_in(*LOGINS["fed1"])
AL.sign_in(*LOGINS["fedlock"])
A1.token, _ = A1.oauth("read write follow push")
AL.token, _ = AL.oauth("read write follow push")
B.token = token("alice")


def resolve(client, acct):
    r = client.get("/api/v2/search?" + urllib.parse.urlencode({"q": acct, "resolve": "true", "type": "accounts"}))
    hits = (r.json or {}).get("accounts", [])
    return hits[0] if hits else None


def find_status(client, url):
    r = client.get("/api/v2/search?" + urllib.parse.urlencode({"q": url, "resolve": "true", "type": "statuses"}))
    hits = (r.json or {}).get("statuses", [])
    return hits[0] if hits else None


def notifications(client, kind):
    return client.get("/api/v1/notifications?types[]=" + kind).json or []


print("— discovery")
wf = Client("https://" + B_HOST).get("/.well-known/webfinger?resource=acct:alice@" + B_HOST, token=False)
check("B webfinger", wf.status == 200 and "self" in wf.text, wf)
AL.patch("/api/v1/accounts/update_credentials", {"locked": "true", "display_name": "Locked Fed"})
check("AL locked", AL.get("/api/v1/accounts/verify_credentials").json["locked"] is True)
alice_on_a = resolve(A1, "@alice@" + B_HOST)
check("A resolves alice@B", alice_on_a and alice_on_a["acct"] == "alice@" + B_HOST, alice_on_a)
fed1_on_b = resolve(B, "@fed1@" + A_HOST)
check("B resolves fed1@A", fed1_on_b and fed1_on_b["acct"] == "fed1@" + A_HOST, fed1_on_b)
lock_on_b = resolve(B, "@fedlock@" + A_HOST)
check("B sees fedlock@A as locked", lock_on_b and lock_on_b["locked"] is True, lock_on_b)

print("— follows")
r = A1.post("/api/v1/accounts/%s/follow" % alice_on_a["id"])
check("A1 follows alice", r.status == 200, r)
rel = wait_for(lambda: (lambda j: j and j[0]["following"] and j[0])(A1.get("/api/v1/accounts/relationships?id[]=" + alice_on_a["id"]).json), 60)
check("alice@B accepts A1's follow", rel and rel["following"], rel)
me_b = B.get("/api/v1/accounts/verify_credentials").json
check("B lists fed1 as follower", wait_for(lambda: any(a["acct"] == "fed1@" + A_HOST for a in B.get("/api/v1/accounts/%s/followers" % me_b["id"]).json), 30))
check("B notified of follow", wait_for(lambda: any(n["account"]["acct"] == "fed1@" + A_HOST for n in notifications(B, "follow")), 30))
r = B.post("/api/v1/accounts/%s/follow" % fed1_on_b["id"])
check("alice follows fed1", wait_for(lambda: B.get("/api/v1/accounts/relationships?id[]=" + fed1_on_b["id"]).json[0]["following"], 60))
# An interrupted earlier run may have left alice following fedlock.
B.post("/api/v1/accounts/%s/unfollow" % lock_on_b["id"])
me_al = AL.get("/api/v1/accounts/verify_credentials").json
wait_for(lambda: not any(a["acct"] == "alice@" + B_HOST for a in AL.get("/api/v1/accounts/%s/followers" % me_al["id"]).json), 60)
r = B.post("/api/v1/accounts/%s/follow" % lock_on_b["id"])
check("alice's follow of locked account is requested", r.json and r.json.get("requested"), r)
req = wait_for(lambda: AL.get("/api/v1/follow_requests").json, 60)
check("fedlock sees alice's follow request", req and req[0]["acct"] == "alice@" + B_HOST, req)
if req:
    r = AL.post("/api/v1/follow_requests/%s/authorize" % req[0]["id"])
    check("fedlock authorizes", r.status == 200, r)
check("alice now follows fedlock", wait_for(lambda: B.get("/api/v1/accounts/relationships?id[]=" + lock_on_b["id"]).json[0]["following"], 60))

print("— posts from B")
img = B.post("/api/v2/media", {"description": "a gradient"}, files={"file": ("plain.jpg", open(M + "/plain.jpg", "rb").read(), "image/jpeg")})
check("B uploads image", img.status in (200, 202), img)
media_id = img.json["id"]
wait_for(lambda: B.get("/api/v1/media/" + media_id).status == 200, 60)
s1 = B.post("/api/v1/statuses", {"status": "Hello @fed1@%s from B #fastodontest :)" % A_HOST, "media_ids[]": media_id, "visibility": "public", "language": "en"})
check("alice posts public with mention, tag and image", s1.status == 200, s1)
s1 = s1.json
st_a = wait_for(lambda: find_status(A1, s1["url"]), 60)
check("A1 finds alice's post", st_a, s1["url"])
home = wait_for(lambda: [s for s in A1.get("/api/v1/timelines/home").json if s["uri"] == s1["uri"]], 60)
check("alice's post in A1's home", home)
if home:
    h = home[0]
    st_a = st_a or h  # search-by-URL failure is reported above; carry on with the pushed copy
    check("remote media present on A", h["media_attachments"] and h["media_attachments"][0]["remote_url"], h["media_attachments"])
    if h["media_attachments"]:
        u = h["media_attachments"][0]["url"]
        r = A1.get(u, token=False)
        check("remote media cached and served by A", r.status == 200 and r.header("Content-Type", ).startswith("image/"), (u, r.status))
        check("description federated", h["media_attachments"][0]["description"] == "a gradient", h["media_attachments"][0])
    check("tag federated", any(t["name"] == "fastodontest" for t in h["tags"]), h["tags"])
    check("mention of fed1 resolved", any(m["acct"] == "fed1" for m in h["mentions"]), h["mentions"])
check("A1 notified of mention", wait_for(lambda: any((n["status"] or {}).get("uri") == s1["uri"] for n in notifications(A1, "mention")), 30))
check("tag timeline on A has it", wait_for(lambda: any(s["uri"] == s1["uri"] for s in A1.get("/api/v1/timelines/tag/fastodontest").json), 30))

print("— interactions from A")
r = A1.post("/api/v1/statuses/%s/favourite" % st_a["id"])
check("A1 favourites", r.status == 200, r)
r = A1.post("/api/v1/statuses/%s/reblog" % st_a["id"])
check("A1 boosts", r.status == 200, r)
rep = A1.post("/api/v1/statuses", {"status": "@alice@%s reply from A" % B_HOST, "in_reply_to_id": st_a["id"]})
check("A1 replies", rep.status == 200, rep)
check("B notified of favourite", wait_for(lambda: any((n["status"] or {}).get("id") == s1["id"] for n in notifications(B, "favourite")), 60))
check("B notified of boost", wait_for(lambda: any((n["status"] or {}).get("id") == s1["id"] for n in notifications(B, "reblog")), 60))
check("B notified of reply", wait_for(lambda: any((n["status"] or {}).get("in_reply_to_id") == s1["id"] for n in notifications(B, "mention")), 60))
check("B counts updated", wait_for(lambda: (lambda s: s["favourites_count"] >= 1 and s["reblogs_count"] >= 1 and s["replies_count"] >= 1)(B.get("/api/v1/statuses/" + s1["id"]).json), 60), B.get("/api/v1/statuses/" + s1["id"]).json)
ctx = B.get("/api/v1/statuses/%s/context" % s1["id"]).json
check("reply in B's thread", any("reply from A" in d["content"] for d in ctx["descendants"]), ctx)
r = A1.post("/api/v1/statuses/%s/unfavourite" % st_a["id"])
check("A1 unfavourites", r.status == 200)
check("B count drops after unfavourite", wait_for(lambda: B.get("/api/v1/statuses/" + s1["id"]).json["favourites_count"] == 0, 60))

print("— edits and deletes from B")
r = B.put("/api/v1/statuses/" + s1["id"], {"status": "Edited hello @fed1@%s #fastodontest" % A_HOST, "media_ids[]": media_id, "language": "en"})
check("alice edits", r.status == 200, r)
check("edit reaches A", wait_for(lambda: "Edited hello" in A1.get("/api/v1/statuses/" + st_a["id"]).json["content"], 60))
hist = A1.get("/api/v1/statuses/%s/history" % st_a["id"]).json
check("edit history on A", isinstance(hist, list) and len(hist) >= 2, hist)
check("A1 notified of edit of boosted post", wait_for(lambda: any((n["status"] or {}).get("uri") == s1["uri"] for n in notifications(A1, "update")), 60))
s2 = B.post("/api/v1/statuses", {"status": "to be deleted", "visibility": "public"}).json
st2_a = wait_for(lambda: find_status(A1, s2["url"]), 60)
check("A sees second post", st2_a)
B.delete("/api/v1/statuses/" + s2["id"])
check("delete reaches A", wait_for(lambda: A1.get("/api/v1/statuses/" + st2_a["id"]).status == 404, 60))

print("— visibility")
priv = B.post("/api/v1/statuses", {"status": "followers only", "visibility": "private"}).json
check("follower A1 gets private post", wait_for(lambda: any(s["uri"] == priv["uri"] for s in A1.get("/api/v1/timelines/home").json), 60))
check("private post hidden from non-follower search", not find_status(Client("https://" + A_HOST), priv["url"]))
dm = B.post("/api/v1/statuses", {"status": "@fed1@%s secret" % A_HOST, "visibility": "direct"}).json
conv = wait_for(lambda: [c for c in A1.get("/api/v1/conversations").json if c["last_status"] and c["last_status"]["uri"] == dm["uri"]], 60)
check("DM shows as A1 conversation", conv)
check("DM not in fedlock's notifications", not any(n.get("status") and n["status"]["uri"] == dm["uri"] for n in AL.get("/api/v1/notifications").json))
dmr = A1.post("/api/v1/statuses", {"status": "@alice@%s secret reply" % B_HOST, "visibility": "direct", "in_reply_to_id": conv[0]["last_status"]["id"]}) if conv else None
check("DM reply reaches B as conversation", dmr and wait_for(lambda: any(c["last_status"] and "secret reply" in c["last_status"]["content"] for c in B.get("/api/v1/conversations").json), 60))

print("— polls")
poll = B.post("/api/v1/statuses", {"status": "pick one", "poll[options][]": ["red", "blue"], "poll[expires_in]": "300", "poll[multiple]": "false"}).json
pa = wait_for(lambda: find_status(A1, poll["url"]), 60)
check("poll arrives", pa and pa["poll"] and len(pa["poll"]["options"]) == 2, pa)
if pa:
    r = A1.post("/api/v1/polls/%s/votes" % pa["poll"]["id"], {"choices[]": "1"})
    check("A1 votes remotely", r.status == 200 and r.json["voted"], r)
    check("vote counted on B", wait_for(lambda: B.get("/api/v1/polls/" + poll["poll"]["id"]).json["options"][1]["votes_count"] == 1, 60), B.get("/api/v1/polls/" + poll["poll"]["id"]).json)
open(state("poll_ids"), "w").write(json.dumps({"b_poll": poll["poll"]["id"], "a_status": pa and pa["id"], "b_status": poll["id"]}))

print("— quotes")
qa = A1.post("/api/v1/statuses", {"status": "quoting alice", "quoted_status_id": st_a["id"]})
check("A1 quotes alice's post", qa.status == 200, qa)
if qa.status == 200:
    q = qa.json
    check("quote is accepted (alice's default policy: public)", wait_for(lambda: (A1.get("/api/v1/statuses/" + q["id"]).json.get("quote") or {}).get("state") == "accepted", 60), A1.get("/api/v1/statuses/" + q["id"]).json.get("quote"))
    check("B sees quote notification", wait_for(lambda: any(n.get("type") == "quote" for n in B.get("/api/v1/notifications").json), 60), [n["type"] for n in B.get("/api/v1/notifications").json])
    count = lambda: B.get("/api/v1/statuses/" + s1["id"]).json["quotes_count"]
    quoted = lambda: [n for n in B.get("/api/v1/notifications?types[]=quote").json if (n["status"] or {}).get("uri") == q["uri"]]
    check("B counts the quote", wait_for(lambda: count() == 1 and quoted(), 60), count())
    check("A1 deletes the quote", A1.delete("/api/v1/statuses/" + q["id"]).status == 200)
    check("B revokes it: count back to 0, notification gone", wait_for(lambda: count() == 0 and not quoted(), 60), count())

print("— blocks")
# Before the profile update: its pins sync, fetching as a blocked fed1, drops the pins, as upstream.
B.post("/api/v1/accounts/%s/block" % fed1_on_b["id"])
check("block removes A1's follow", wait_for(lambda: not A1.get("/api/v1/accounts/relationships?id[]=" + alice_on_a["id"]).json[0]["following"], 60))
B.post("/api/v1/accounts/%s/unblock" % fed1_on_b["id"])
A1.post("/api/v1/accounts/%s/follow" % alice_on_a["id"])
check("A1 follows again after unblock", wait_for(lambda: A1.get("/api/v1/accounts/relationships?id[]=" + alice_on_a["id"]).json[0]["following"], 60))

print("— profile updates")
r = B.patch("/api/v1/accounts/update_credentials", {"display_name": "Alice of B", "note": "Bio from B", "fields_attributes[0][name]": "Site", "fields_attributes[0][value]": "https://example.org"}, files={"avatar": ("a.png", open(M + "/base.png", "rb").read(), "image/png")})
check("alice updates profile with avatar", r.status == 200, r)
check("profile update reaches A", wait_for(lambda: A1.get("/api/v1/accounts/" + alice_on_a["id"]).json["display_name"] == "Alice of B", 60))
acct = A1.get("/api/v1/accounts/" + alice_on_a["id"]).json
check("remote avatar served by A", "missing" not in acct["avatar"] and A1.get(acct["avatar"], token=False).status == 200, acct["avatar"])
check("fields federated", acct["fields"] and acct["fields"][0]["name"] == "Site", acct["fields"])

print("— pins")
for p in B.get("/api/v1/accounts/%s/statuses?pinned=true" % me_b["id"]).json or []:  # five at most: drop earlier runs'
    B.post("/api/v1/statuses/%s/unpin" % p["id"])
r = B.post("/api/v1/statuses/%s/pin" % s1["id"])
check("alice pins", r.status == 200, r)

print("— reports")
r = A1.post("/api/v1/reports", {"account_id": alice_on_a["id"], "status_ids[]": st_a["id"], "comment": "federation test report", "forward": "true", "category": "other"})
check("A1 reports alice with forward", r.status == 200, r)
check("forwarded report on B", wait_for(lambda: any("federation test report" in (x.get("comment") or "") for x in B.get("/api/v1/admin/reports").json or []), 60), B.get("/api/v1/admin/reports"))

print("— unfollow")
AL_on_b = lock_on_b
B.post("/api/v1/accounts/%s/unfollow" % AL_on_b["id"])
me_al = AL.get("/api/v1/accounts/verify_credentials").json
check("unfollow reaches A", wait_for(lambda: not any(a["acct"] == "alice@" + B_HOST for a in AL.get("/api/v1/accounts/%s/followers" % me_al["id"]).json), 60))

summary()
