# B run as separate web, streaming and worker processes, then each piece restarted.
import json, os, subprocess, sys, time, urllib.parse
from fx import *

B = Client(B, token("alice"))
A1 = Client(A, token("fed1"))
TAG = "split" + os.urandom(3).hex()


def stream(seconds, name):
    out = state("stream_%s.json" % name)
    proc = subprocess.Popen(["bun", GATE + "/stream.ts", B.base, B.token, str(seconds), out, "hashtag=" + TAG, "user"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(4)
    return proc, out


def streamed(out, uri):
    data = json.load(open(out))
    vias = {e["via"] for e in data["events"] if e["event"] == "update" and isinstance(e["payload"], dict) and e["payload"].get("uri") == uri}
    return vias, data["notes"]


def post(text):
    r = B.post("/api/v1/statuses", json_body={"status": "@fed1@%s %s #%s" % (A_HOST, text, TAG), "visibility": "public"})
    check("B: post %s" % text, r.status == 200, r)
    return r.json["uri"] if r.status == 200 else ""


def on_a(uri, timeout=60):
    return wait_for(lambda: (lambda ns: isinstance(ns, list) and any((n["status"] or {}).get("uri") == uri for n in ns))(A1.get("/api/v1/notifications?types[]=mention&limit=15").json), timeout)


def systemctl(*args):
    return ssh("systemctl %s; systemctl is-active %s" % (" ".join(args), args[-1])).strip().splitlines()[-1]


def b_up():
    return wait_for(lambda: "OK" in ssh("curl -s 127.0.0.1:3001/health"), 60)


# B runs as one unit: split for this test, joined again at the end, even if the test dies.
ssh("systemctl stop mastodon2 && systemctl start mastodon2-web mastodon2-streaming mastodon2-worker")
try:
    b_up()
    units = ssh("systemctl is-active mastodon2 mastodon2-web mastodon2-streaming mastodon2-worker").split()
    check("split units running, server stopped", units == ["inactive", "active", "active", "active"], units)

    # Web, worker and streaming each do their part.
    proc, out = stream(45, "split1")
    uri = post("split check")
    check("A got it: worker delivered", on_a(uri))
    search = A1.get("/api/v2/search?type=statuses&resolve=true&q=" + urllib.parse.quote(uri)).json["statuses"]
    reply = A1.post("/api/v1/statuses", json_body={"status": "@alice@%s reply %s" % (B_HOST, TAG), "in_reply_to_id": search[0]["id"] if search else None})
    check("B got the reply: web inbox, worker processed", wait_for(lambda: any((n["status"] or {}).get("uri") == reply.json["uri"] for n in B.get("/api/v1/notifications?types[]=mention&limit=15").json), 60))
    proc.wait()
    vias, notes = streamed(out, uri)
    check("streamed over websocket and SSE", vias == {"ws", "sse"}, (vias, notes))

    # Jobs wait in Redis while the worker is down, and run when it is back. A post deleted
    # while its jobs wait is never delivered or streamed.
    proc, out = stream(120, "split5")
    check("worker stopped", systemctl("stop", "mastodon2-worker") == "inactive")
    uri = post("worker down")
    gone = B.post("/api/v1/statuses", json_body={"status": "@fed1@%s deleted while queued #%s" % (A_HOST, TAG), "visibility": "public"}).json
    check("B: delete a post before its jobs run", B.delete("/api/v1/statuses/%s" % gone["id"]).status == 200)
    check("not delivered while the worker is down", not on_a(uri, 15))
    queued = ssh("redis-cli -p 6380 llen queue:push; redis-cli -p 6380 llen queue:default").split()
    check("jobs queued in Redis", any(int(n) > 0 for n in queued), queued)
    check("worker started", systemctl("start", "mastodon2-worker") == "active")
    check("delivered once the worker is back", on_a(uri, 90))
    check("the deleted post is not delivered", not on_a(gone["uri"], 15))
    proc.wait()
    vias, notes = streamed(out, uri)
    check("streamed once the worker is back", vias == {"ws", "sse"}, (vias, notes))
    check("the deleted post is not streamed", not streamed(out, gone["uri"])[0], notes)

    # A killed worker: its in-flight jobs come back, nothing is lost.
    ssh("systemctl kill -s KILL mastodon2-worker")
    time.sleep(3)
    check("killed worker restarted by systemd", ssh("systemctl is-active mastodon2-worker").strip() == "active")
    uri = post("after kill")
    check("delivered after kill", on_a(uri, 90))

    # Restarting web leaves the streaming connections up.
    proc, out = stream(40, "split2")
    check("web restarted", systemctl("restart", "mastodon2-web") == "active")
    check("web answers again", wait_for(lambda: B.get("/api/v1/instance").status == 200, 30))
    uri = post("after web restart")
    proc.wait()
    vias, notes = streamed(out, uri)
    check("stream kept across web restart", vias == {"ws", "sse"} and not any("close" in n for n in notes[:-1]), (vias, notes))

    # Restarting streaming drops its clients only; new ones connect.
    check("streaming restarted", systemctl("restart", "mastodon2-streaming") == "active")
    time.sleep(2)
    proc, out = stream(25, "split3")
    uri = post("after streaming restart")
    proc.wait()
    vias, notes = streamed(out, uri)
    check("new stream after streaming restart", vias == {"ws", "sse"}, (vias, notes))

    # Redis restart: every process reconnects.
    check("redis restarted", systemctl("restart", "redis-server@i2") == "active")
    time.sleep(3)
    check("web after redis restart", wait_for(lambda: B.get("/api/v1/timelines/home?limit=1").status == 200, 30))
    proc, out = stream(30, "split4")
    uri = post("after redis restart")
    check("delivered after redis restart", on_a(uri, 90))
    proc.wait()
    vias, notes = streamed(out, uri)
    check("streamed after redis restart", vias == {"ws", "sse"}, (vias, notes))

    # PostgreSQL restart: every process reconnects.
    check("postgres restarted", systemctl("restart", "postgresql") == "active")
    time.sleep(3)
    check("web after postgres restart", wait_for(lambda: B.get("/api/v1/timelines/home?limit=1").status == 200, 30))
    uri = post("after postgres restart")
    check("delivered after postgres restart", on_a(uri, 90))

    errors = ssh("journalctl -u mastodon2-web -u mastodon2-streaming -u mastodon2-worker --since '-15 min' --no-pager -o cat | sed -E 's/\\x1b\\[[0-9;]*m//g' | grep -E ' (WARN|ERROR) |status=5' | cut -c1-220 | sort | uniq -c | head -20")
    print(errors)
finally:
    ssh("systemctl stop mastodon2-web mastodon2-streaming mastodon2-worker && systemctl start mastodon2")
check("B runs as one unit again", b_up())
summary()
