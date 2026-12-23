# Media: every format a person uploads, processed, served, and limits enforced. Runs on A as fed1.
import subprocess, sys, tempfile
from fx import *

M = MEDIA
A = Client(A, token("fed1"))

FILES = [
    ("gps.jpg", "image/jpeg", "image"), ("plain.jpg", "image/jpeg", "image"), ("base.png", "image/png", "image"),
    ("photo.webp", "image/webp", "image"), ("photo.avif", "image/avif", "image"), ("photo.heic", "image/heic", "image"),
    ("anim.gif", "image/gif", "gifv"), ("video.mp4", "video/mp4", "video"), ("video.webm", "video/webm", "video"),
    ("video.mov", "video/quicktime", "gifv"), ("audio.mp3", "audio/mpeg", "audio"), ("audio.ogg", "audio/ogg", "audio"),
    ("audio.wav", "audio/wav", "audio"), ("audio.flac", "audio/flac", "audio"), ("audio.m4a", "audio/mp4", "audio"),
    ("audio.opus", "audio/opus", "audio"), ("rich.jpg", "image/jpeg", "image"), ("text.png", "image/png", "image"),
    ("geo.mp4", "video/mp4", "video"),
]
REFUSED = {"photo.avif", "photo.heic"}  # Mastodon 5.0 does not accept them either
B = Client(A.base, token("fedlock"))


def upload(name, ctype, extra=None):
    return A.post("/api/v2/media", extra or {}, files={"file": (name, open(M + "/" + name, "rb").read(), ctype)})


def processed(media_id):
    r = A.get("/api/v1/media/" + media_id)
    return r.json if r.status == 200 and r.json.get("url") else None


def identify(data, suffix):
    with tempfile.NamedTemporaryFile(suffix=suffix) as f:
        f.write(data); f.flush()
        out = subprocess.run(["magick", "identify", "-format", "%m %wx%h|", f.name + "[0]"], capture_output=True, text=True)
        fields = subprocess.run(["vipsheader", "-a", f.name], capture_output=True, text=True).stdout
        return out.stdout + " ".join(l.split(":")[0] for l in fields.splitlines() if re.match(r"(exif-|xmp-data|iptc-data|png-comment)", l))


def tags(data):
    with tempfile.NamedTemporaryFile(suffix=".mp4") as f:
        f.write(data); f.flush()
        out = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format_tags:stream_tags", "-of", "json", f.name], capture_output=True, text=True)
        return out.stdout


def probe(data, suffix):
    with tempfile.NamedTemporaryFile(suffix=suffix) as f:
        f.write(data); f.flush()
        out = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "stream=codec_type,codec_name,width,height", "-of", "csv=p=0", f.name], capture_output=True, text=True)
        return out.stdout.strip().replace("\n", "; ")


ids = []
print("— uploads")
for name, ctype, kind in FILES:
    r = upload(name, ctype, {"description": "alt for " + name, "focus": "0.5,-0.25"} if kind == "image" else {"description": "alt for " + name})
    if name in REFUSED:
        check("%s refused with 422" % name, r.status == 422, r)
        continue
    if not check("upload %s accepted" % name, r.status in (200, 202), r):
        continue
    m = r.json if r.status == 200 and r.json.get("url") else wait_for(lambda: processed(r.json["id"]), 180, 3)
    if not check("%s processed" % name, m, A.get("/api/v1/media/" + r.json["id"])):
        continue
    ids.append(m["id"])
    check("%s type is %s" % (name, kind), m["type"] == kind, m["type"])
    check("%s description kept" % name, m["description"] == "alt for " + name, m["description"])
    orig = A.get(m["url"], token=False)
    prev = A.get(m["preview_url"], token=False) if m.get("preview_url") else None
    check("%s original served" % name, orig.status == 200, (m["url"], orig.status))
    check("%s preview served" % name, prev is None or prev.status == 200, (m.get("preview_url"), prev and prev.status))
    meta = m.get("meta") or {}
    if kind == "image":
        check("%s blurhash" % name, m.get("blurhash"), m)
        info = identify(orig.body, ".img")
        check("%s original is a web image (%s)" % (name, info.split("|")[0]), info.split(" ")[0] in ("JPEG", "PNG", "WEBP", "GIF"), info)
        check("%s focus kept" % name, (meta.get("focus") or {}).get("x") == 0.5, meta.get("focus"))
        check("%s small meta" % name, meta.get("small", {}).get("width"), meta)
        check("%s original has no metadata" % name, info.split("|")[1].strip() == "" and b"Secret" not in orig.body, info)
        pinfo = identify(prev.body, ".img") if prev else "|"
        check("%s preview has no metadata" % name, pinfo.split("|")[1].strip() == "" and b"Secret" not in prev.body, pinfo)
        if name == "gps.jpg":
            o = meta.get("original", {})
            check("EXIF orientation applied (portrait 1200x1600)", o.get("width") == 1200 and o.get("height") == 1600, o)
    elif kind in ("video", "gifv"):
        p = probe(orig.body, ".mp4")
        check("%s served as H.264 mp4 (%s)" % (name, p), "h264" in p, p)
        if kind == "gifv":
            check("gifv has no audio", "audio" not in p, p)
        check("%s has duration" % name, meta.get("original", {}).get("duration") or kind == "gifv", meta)
        check("%s preview image" % name, prev and prev.header("Content-Type").startswith("image/"), m.get("preview_url"))
        t = tags(orig.body)
        check("%s has no location or title metadata" % name, "Secret" not in t and "location" not in t.lower(), t[:300])
    elif kind == "audio":
        p = probe(orig.body, ".mp3")
        check("%s served as audio (%s)" % (name, p), "audio" in p, p)
        check("%s has duration" % name, meta.get("original", {}).get("duration"), meta)

print("— large uploads (second account, upload rate limit)")
for name, ctype in [("noise2400.jpg", "image/jpeg"), ("noise3500.jpg", "image/jpeg"), ("big.mp4", "video/mp4")]:
    size = os.path.getsize(M + "/" + name)
    r = B.post("/api/v2/media", {}, files={"file": (name, open(M + "/" + name, "rb").read(), ctype)}, timeout=300)
    if check("%s (%.1f MB) accepted" % (name, size / 1e6), r.status in (200, 202), r):
        m = r.json if r.status == 200 and r.json.get("url") else wait_for(lambda: (lambda x: x.json if x.status == 200 and x.json.get("url") else None)(B.get("/api/v1/media/" + r.json["id"])), 300, 5)
        check("%s processed" % name, m, r.json["id"])
        if m and ctype.startswith("video"):
            check("big video served as H.264", "h264" in probe(B.get(m["url"], token=False).body, ".mp4"))

print("— limits and errors")
r = upload("huge.jpg", "image/jpeg")
check("22 MB image refused with 422", r.status == 422, r)
r = upload("fake.png", "image/png")
check("non-image refused with 422", r.status == 422, r)
r = A.post("/api/v2/media", {}, files={"file": ("x.exe", b"MZ\x90\x00" * 100, "application/x-msdownload")})
check("unsupported type refused with 422", r.status == 422, r)

print("— update, thumbnail, attach, delete")
if ids:
    r = A.put("/api/v1/media/" + ids[0], {"description": "new alt", "focus": "-0.5,0.5"})
    check("update description and focus", r.status == 200 and r.json["description"] == "new alt" and r.json["meta"]["focus"]["x"] == -0.5, r)
    audio = [i for i in ids if A.get("/api/v1/media/" + i).json["type"] == "audio"]
    if audio:
        r = A.put("/api/v1/media/" + audio[0], {}, files={"thumbnail": ("t.png", open(M + "/base.png", "rb").read(), "image/png")})
        check("audio custom thumbnail", r.status == 200 and r.json.get("preview_url"), r)
    four = ids[:4]
    s = A.post("/api/v1/statuses", {"status": "four attachments", "media_ids[]": four, "sensitive": "true", "spoiler_text": "cw"})
    check("post with 4 attachments", s.status == 200 and len(s.json["media_attachments"]) == 4, s)
    s5 = A.post("/api/v1/statuses", {"status": "five", "media_ids[]": ids[4:9]})
    check("5 attachments refused", s5.status == 422, s5)
    r = A.get("/api/v1/media/" + four[0])
    check("attached media is no longer editable (404)", r.status == 404, r)
    if len(ids) > 9:
        r = A.delete("/api/v1/media/" + ids[9])
        check("delete unattached media", r.status == 200, r)
    if s.status == 200:
        page = Client(A.base).get(s.json["url"], token=False)
        check("public page of media post", page.status == 200, page.status)
        r = A.delete("/api/v1/statuses/" + s.json["id"])
        check("delete returns media for redraft", r.status == 200 and len(r.json["media_attachments"]) == 4, r)
summary()
