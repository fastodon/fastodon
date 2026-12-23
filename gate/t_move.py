# Account migration: an account on A moves to a new account on B, and its followers on both
# servers follow it there.
import os, re, sys
from fx import *

A_BASE, B_BASE = A, B
R = os.urandom(3).hex()
OLD, NEW = "mvold" + R, "mvnew" + R
CTL = {"A": "/root/mctl", "B": "cd /home/mastodon/live2 && sudo -u mastodon -H env RAILS_ENV=production nice -n 19 /usr/local/bin/mastodon"}
print("accounts", OLD, NEW)


def create(where, name):
    out = ssh("%s accounts create %s --email %s --confirmed --approve 2>&1" % (CTL[where], name, address(name)))
    m = re.search(r"password: (\S+)", out, re.I)
    check("create %s on %s" % (name, where), m, out[-300:])
    return m.group(1)


def session(base, name, password):
    c = Client(base)
    r = c.sign_in(address(name), password)
    check("%s signs in" % name, r.status == 302, r)
    c.token = c.oauth(name="fx move")[0]
    return c


def rel(client, account_id):
    return client.get("/api/v1/accounts/relationships?id[]=%s" % account_id).json[0]


def resolve(client, acct):
    found = [a for a in client.get("/api/v2/search?type=accounts&resolve=true&q=" + acct).json["accounts"] if a["acct"] in (acct, acct.split("@")[0])]
    return found[0] if found else None


FED1 = Client(A_BASE, token("fed1"))
FEDLOCK = Client(A_BASE, token("fedlock"))
ALICE = Client(B_BASE, token("alice"))

old_password = create("A", OLD)
old = session(A_BASE, OLD, old_password)
new = session(B_BASE, NEW, create("B", NEW))
old_id = old.get("/api/v1/accounts/verify_credentials").json["id"]

# Before the move: fed1 follows with options and keeps a note, fedlock mutes, alice on B follows.
r = FED1.post("/api/v1/accounts/%s/follow" % old_id, json_body={"reblogs": False, "notify": True, "languages": ["en"]})
check("fed1 follows the old account", r.status == 200 and r.json["following"], r)
FED1.post("/api/v1/accounts/%s/note" % old_id, json_body={"comment": "met at the meetup"})
FEDLOCK.post("/api/v1/accounts/%s/mute" % old_id, json_body={"notifications": False})
old_on_b = resolve(ALICE, "%s@%s" % (OLD, A_HOST))
check("B resolves the old account", old_on_b)
ALICE.post("/api/v1/accounts/%s/follow" % old_on_b["id"])
check("alice follows the old account", wait_for(lambda: rel(ALICE, old_on_b["id"])["following"], 60))
# Following alice keeps B in the old account's reach (AccountReachFinder) after its followers leave.
alice_on_a = resolve(old, "alice@" + B_HOST)
old.post("/api/v1/accounts/%s/follow" % alice_on_a["id"])
check("old account follows alice", wait_for(lambda: rel(old, alice_on_a["id"])["following"], 60))

# The alias on B, then the move on A.
r = new.submit("/settings/aliases", "/settings/aliases", {"account_alias[acct]": "%s@%s" % (OLD, A_HOST)}, follow=False)
check("alias added on B", r.status == 302, r)
# Without the alias, A refuses: it checks the target's alsoKnownAs.
r = old.submit("/settings/migration", "/settings/migration", {"account_migration[acct]": "%s@%s" % (NEW, B_HOST), "account_migration[current_password]": old_password}, follow=False)
check("move accepted", r.status == 302, (r.status, re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", r.text))[:400]))

me = old.get("/api/v1/accounts/verify_credentials").json
check("old account shows moved to the new one", (me.get("moved") or {}).get("acct") == "%s@%s" % (NEW, B_HOST), me.get("moved"))

# On A: fed1's follow moves, with its options; the note and the mute carry over.
new_on_a = resolve(FED1, "%s@%s" % (NEW, B_HOST))
check("A resolves the new account", new_on_a)
check("fed1 follows the new account", wait_for(lambda: rel(FED1, new_on_a["id"])["following"], 90), rel(FED1, new_on_a["id"]))
moved = rel(FED1, new_on_a["id"])
check("follow options kept (no boosts, notify, en)", (moved["showing_reblogs"], moved["notifying"], moved.get("languages")) == (False, True, ["en"]), moved)
check("fed1 no longer follows the old account", not rel(FED1, old_id)["following"])
note = rel(FED1, new_on_a["id"])["note"]
check("note copied with the move text", "This user moved from %s" % OLD in note and "met at the meetup" in note, note)
check("fedlock's mute carried over", wait_for(lambda: rel(FEDLOCK, new_on_a["id"])["muting"], 60))
check("mute keeps notifications", rel(FEDLOCK, new_on_a["id"])["muting_notifications"] is False)

# On B: the Move arrives; alice now follows the new local account.
new_id = new.get("/api/v1/accounts/verify_credentials").json["id"]
check("B marks the old account moved", wait_for(lambda: (ALICE.get("/api/v1/accounts/%s" % old_on_b["id"]).json.get("moved") or {}).get("id") == new_id, 90))
check("alice follows the new account", wait_for(lambda: rel(ALICE, new_id)["following"], 90), rel(ALICE, new_id))
check("alice no longer follows the old account", wait_for(lambda: not rel(ALICE, old_on_b["id"])["following"], 60))
counts = new.get("/api/v1/accounts/verify_credentials").json
check("new account counts both followers", wait_for(lambda: new.get("/api/v1/accounts/verify_credentials").json["followers_count"] == 2, 60), counts["followers_count"])

# A second move is refused during the cooldown.
r = old.submit("/settings/migration", "/settings/migration", {"account_migration[acct]": "%s@%s" % (NEW, B_HOST), "account_migration[current_password]": old_password}, follow=False)
check("second move refused (already moved, on cooldown)", r.status == 200 and "You are on cooldown" in r.text, (r.status, re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", r.text))[:300]))

# Cancel the redirect: a data-method=delete link; B hears of it through an Update.
page = old.get("/settings/migration", token=False)
check("cancel redirect link shown", 'href="/settings/migration/redirect"' in page.text and 'data-method="delete"' in page.text)
r = old.request("POST", "/settings/migration/redirect", data={"_method": "delete", "authenticity_token": old.form_token(page.text)}, token=False, follow=False)
check("redirect cancelled", r.status == 302, r)
check("old account no longer moved on A", old.get("/api/v1/accounts/verify_credentials").json.get("moved") is None)
check("B hears the redirect is gone", wait_for(lambda: ALICE.get("/api/v1/accounts/%s" % old_on_b["id"]).json.get("moved") is None, 90))

summary()
