# Reads the emails instance A sent to the SMTP sink on the server.
import email, email.policy, re, time

from fx import ssh


def messages_to(address, since_ms=0):
    names = ssh("grep -l -i 'RCPT TO:<%s>' /root/mailsink/*.eml 2>/dev/null | sort" % address).split()
    out = []
    for name in names:
        stamp = int(name.rsplit("/", 1)[1].split("-")[0])
        if stamp < since_ms:
            continue
        raw = ssh("cat " + name)
        msg = email.message_from_string(raw, policy=email.policy.default)
        html = msg.get_body(("html",))
        text = msg.get_body(("plain",))
        out.append({"subject": str(msg["subject"]), "html": html.get_content() if html else "", "text": text.get_content() if text else "", "file": name, "headers": dict(msg.items())})
    return out


def wait_mail(address, subject_re, since_ms, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        for m in messages_to(address, since_ms):
            if re.search(subject_re, m["subject"], re.I):
                return m
        time.sleep(2)
    return None


def now_ms():
    return int(time.time() * 1000)
