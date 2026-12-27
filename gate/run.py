# The release gate, run by hand against the test servers before a release:
#   python3 gate/run.py [step...]
# tmp/gate.json names the servers and the logins of A's admin, fed1 and fedlock and of B's alice
# (gate.example.json has its keys). With no steps every step runs, in this order:
#   files account api media fed move split cli up mailback cache
# It exits 1 when any step failed.
import os, secrets, subprocess, sys

from fx import A_HOST, CONFIG, GATE, MEDIA, up_fresh, up_switch


def run(*args, **kw):
    return subprocess.run(list(args), **kw).returncode == 0


def py(script, *args):
    return run(sys.executable, os.path.join(GATE, script), *args)


def remote(cmd, script):
    return run("ssh", "-o", "BatchMode=yes", CONFIG["ssh"], cmd, input=open(os.path.join(GATE, script)).read(), text=True)


def cache():
    up = "cd /root/up && cat > up_cache.rb && docker compose -f docker-compose.mastodon.yml run --rm --no-deps -v /root/up/up_cache.rb:/tmp/read.rb:ro web bin/rails runner /tmp/read.rb"
    out = subprocess.run(["ssh", "-o", "BatchMode=yes", CONFIG["ssh"], up], input=open(os.path.join(GATE, "up_cache.rb")).read(), capture_output=True, text=True).stdout
    print(out)
    return "failures: []" in out and "cache log: 0 lines" in out


STEPS = {
    "files": lambda: os.path.exists(os.path.join(MEDIA, "audio.opus")) or run("bash", os.path.join(GATE, "media.sh")),
    "account": lambda: py("t_account.py"),
    "api": lambda: py("t_api.py"),
    "media": lambda: py("t_media.py"),
    "fed": lambda: py("t_fed.py"),
    "move": lambda: py("t_move.py"),
    "split": lambda: py("t_split.py"),
    "cli": lambda: remote("A_HOST=%s MAIL='%s' bash -s %s" % (A_HOST, CONFIG["mail"], secrets.token_hex(3)), "t_cli.sh"),
    "up": lambda: up_fresh() and up_switch("mastodon") and py("t_up.py", "populate") and up_switch("fastodon") and py("t_up.py", "verify", "fastodon")
    and up_switch("mastodon") and py("t_up.py", "verify", "mastodon") and up_switch("fastodon"),
    "mailback": lambda: py("t_mailback.py"),
    "cache": cache,
}

failed = []
for step in sys.argv[1:] or STEPS:
    print("=== " + step, flush=True)
    if not STEPS[step]():
        failed.append(step)
print("\nfailed: " + (" ".join(failed) or "none"))
sys.exit(1 if failed else 0)
