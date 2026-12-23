# Mail queued by Fastodon is delivered by upstream's Sidekiq after a switch back (up instance).
import json, os, re, sys, time
from fx import *

st = json.load(open(state("up_state.json")))
admin = Client(UP, st["admin_token"])
user = Client(UP, st["user_token"])
tag = os.urandom(3).hex()


def redis(cmd):
    return ssh("cd /root/up && docker compose exec -T redis redis-cli " + cmd)


def mail_jobs():
    raw = redis("lrange queue:mailers 0 -1") + "\n" + redis("zrange schedule 0 -1")
    return [json.loads(line) for line in raw.splitlines() if line.startswith("{") and '"queue":"mailers"' in line]


def method(job):
    return job["args"][0]["arguments"][1] if job.get("class") == "Sidekiq::ActiveJob::Wrapper" else job.get("class")


def healthy(port_cmd, timeout=600):
    return wait_for(lambda: "OK" in ssh(port_cmd), timeout=timeout, interval=5)


sink_before = set(ssh("ls /root/mailsink-up").split())
redis("del queue:mailers")
redis("eval \"for _, m in ipairs(redis.call('zrange', 'schedule', 0, -1)) do if string.find(m, '\\\"mailers\\\"', 1, true) then redis.call('zrem', 'schedule', m) end end\" 0")
redis("del retry dead")

# 1. Fastodon, whole: a mention, whose mail is scheduled two minutes out.
r = admin.post("/api/v1/statuses", json_body={"status": "@upuser mail check " + tag, "visibility": "direct"})
check("fastodon: mention posted", r.status == 200, r)
check("fastodon: mention mail scheduled", wait_for(lambda: any(method(j) == "mention" for j in mail_jobs()), timeout=60), mail_jobs())

# 2. Fastodon's web alone, so the rest stays queued.
ssh("cd /root/up && docker compose stop mastodon >/dev/null 2>&1 && docker compose run -d --name upweb --service-ports mastodon mastodon web >/dev/null 2>&1")
check("fastodon web alone is up", healthy("curl -s 127.0.0.1:3100/health", 120))

# A report against an account with open ones mails no one, as upstream: close earlier runs'.
for rep in admin.get("/api/v1/admin/reports?target_account_id=%s" % st["admin_id"]).json or []:
    admin.post("/api/v1/admin/reports/%s/resolve" % rep["id"])
r = user.post("/api/v1/reports", json_body={"account_id": st["admin_id"], "comment": "mail check " + tag, "category": "other"})
check("report filed", r.status == 200, r)
r = admin.post("/api/v1/admin/accounts/%s/action" % st["user_id"], json_body={"type": "none", "text": "mail check " + tag, "send_email_notification": True})
check("warning sent", r.status == 200, r)
# Upstream mails a failed 2FA at most hourly per user: forget an earlier run's.
redis("eval \"for _, k in ipairs(redis.call('keys', '2fa_failure_notification:*')) do redis.call('del', k) end\" 0")
r = Client(UP).sign_in(address("upuser"), st["user_pw"], otp="000000")
check("failed 2FA attempt", r.status in (200, 422) and "otp_attempt" in r.text, r.status)
r = Client(UP).submit("/auth/password/new", "/auth/password", {"user[email]": address("upuser")}, follow=False)
check("password reset requested", r.status in (302, 303), r)
# Registrations are closed (the default): an account made by the CLI is sent the confirmation.
out = ssh("cd /root/up && docker compose run --rm -T --no-deps mastodon mastodon accounts create mb%s --email %s --approve 2>&1" % (tag, address("mb" + tag)))
check("account created", "New password" in out, out)
confirm = [j for j in mail_jobs() if method(j) == "confirmation_instructions"]
token = confirm[0]["args"][0]["arguments"][3]["args"][1] if confirm else ""
r = Client(UP).get("/auth/confirmation?confirmation_token=" + token, token=False, follow=False)
check("confirmed from the queued mail's token", r.status in (302, 303), r)

jobs = mail_jobs()
kinds = sorted(method(j) for j in jobs)
print("queued by Fastodon:", kinds)
want = {"mention", "new_report", "warning", "failed_2fa", "reset_password_instructions", "confirmation_instructions", "welcome"}
check("every mail queued", want <= set(kinds), kinds)
check("all as ActionMailer::MailDeliveryJob", all(j["class"] == "Sidekiq::ActiveJob::Wrapper" and j.get("wrapped") == "ActionMailer::MailDeliveryJob" and j.get("retry") is True for j in jobs), [j["class"] for j in jobs])

# 3. Switch back, as the docs say.
ssh("docker rm -f upweb >/dev/null")
up_switch("mastodon")
check("upstream Sidekiq is up", wait_for(lambda: redis("scard processes").strip() not in ("", "0"), timeout=900, interval=10))
# The welcome mail is due in an hour: bring it forward.
redis("eval \"for _, m in ipairs(redis.call('zrange', 'schedule', 0, -1)) do if string.find(m, '\\\"welcome\\\"', 1, true) then redis.call('zadd', 'schedule', 'XX', ARGV[1], m) end end\" 0 %d" % time.time())


def delivered():
    return not mail_jobs() and redis("zcard retry").strip() == "0" and redis("zcard dead").strip() == "0"


check("upstream Sidekiq ran every mail job", wait_for(delivered, timeout=600, interval=10), (mail_jobs(), redis("zrange retry 0 -1"), redis("zrange dead 0 -1")))
check("no retries or dead jobs", redis("zcard retry").strip() == "0" and redis("zcard dead").strip() == "0", redis("zrange retry 0 -1")[:600])
new = sorted(set(ssh("ls /root/mailsink-up").split()) - sink_before)
subjects = []
for name in new:
    head = ssh("sed -n '1,40p' /root/mailsink-up/" + name)
    to = re.search(r"^To: (.*)$", head, re.M)
    subject = re.search(r"^Subject: (.*)$", head, re.M)
    subjects.append(((to.group(1) if to else "?"), (subject.group(1) if subject else "?")))
for item in subjects:
    print("  delivered:", item)
check("upstream delivered each mail", len(new) >= len(want), subjects)
log = ssh("cd /root/up && docker compose logs --no-color sidekiq 2>&1 | grep -E 'ERROR|WARN|Discarded|Error performing'")
# Fastodon's Rails-cache entries are JSON, which Rails reads as a miss: known, and not mail.
print("  cache misses logged:", log.count("Unrecognized payload prefix"))
log = "\n".join(line for line in log.splitlines() if "Unrecognized payload prefix" not in line)
check("upstream Sidekiq log clean", not log.strip(), log[:800])

# 4. Back to Fastodon.
check("fastodon is up again", up_switch("fastodon"))
summary()
