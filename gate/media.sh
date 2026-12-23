#!/bin/bash
# Writes the media the checks upload to tmp/gate/media, with ImageMagick 7 and FFmpeg.
set -e
GATE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$GATE/../tmp/gate/media" && cd "$GATE/../tmp/gate/media"
f() { ffmpeg -loglevel error -y "$@"; }
magick -size 1600x1200 gradient:'#3355ff-#ff8844' -fill white -draw 'rectangle 600,40 1000,240' base.png
magick base.png -quality 90 plain.jpg
python3 -I "$GATE/exif.py"
magick base.png -quality 80 photo.webp
magick base.png photo.avif
magick base.png photo.heic
magick base.png -set comment SecretComment -set Author SecretAuthor text.png
magick -delay 20 -size 200x200 xc:red xc:green xc:blue -loop 0 anim.gif
magick -size 3600x3600 xc: +noise Random -quality 92 huge.jpg
magick -size 2400x2400 xc: +noise Random -quality 85 noise2400.jpg
magick -size 3500x3500 xc: +noise Random -quality 80 noise3500.jpg
printf 'not an image' > fake.png
f -f lavfi -i testsrc=duration=3:size=640x360:rate=25 -f lavfi -i sine=frequency=440:duration=3 -c:v libx264 -pix_fmt yuv420p -c:a aac -shortest video.mp4
f -f lavfi -i testsrc=duration=3:size=640x360:rate=25 -f lavfi -i sine=frequency=440:duration=3 -c:v libvpx-vp9 -c:a libopus -shortest video.webm
f -f lavfi -i testsrc=duration=3:size=640x360:rate=25 -c:v libx265 -tag:v hvc1 -pix_fmt yuv420p video.mov
f -i video.mp4 -c copy -metadata title=SecretTitle -metadata location="+22.2830+114.1700/" -metadata "com.apple.quicktime.location.ISO6709=+22.2830+114.1700+010.000/" -movflags use_metadata_tags geo.mp4
f -f lavfi -i testsrc2=duration=20:size=1920x1080:rate=30 -f lavfi -i sine=duration=20 -c:v libx264 -b:v 16M -pix_fmt yuv420p -c:a aac big.mp4
for a in mp3 ogg wav flac m4a opus; do f -f lavfi -i sine=frequency=330:duration=4 audio.$a; done
