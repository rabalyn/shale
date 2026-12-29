#!/bin/sh
# Makes the pictures and the video of Shale's Immich test environment in fixtures/. They are committed: nobody has to run this. Everything
# is drawn here (colour gradients with invented camera data and a place in Greenwich), so there is no foreign licence. It needs
# ImageMagick (`magick`), libheif (`heif-enc`), ffmpeg and exiftool. The tests read the sizes and the camera from the files named here.
set -eu
cd "$(dirname "$0")/fixtures"

# $1 file: camera data, date and a place, once in EXIF and once in XMP (EXT-451 asks that both go when the location is removed)
tag() {
  exiftool -q -overwrite_original \
    -Make='Lantern Works' -Model='LW Cam 1' -LensModel='LW 35mm F2' -ExposureTime=1/250 -FNumber=4 -ISO=200 -FocalLength=35 \
    -DateTimeOriginal='2024:06:15 10:30:00' -OffsetTimeOriginal='+01:00' \
    -GPSLatitude=51.4769 -GPSLatitudeRef=N -GPSLongitude=0.0005 -GPSLongitudeRef=W \
    -XMP-exif:GPSLatitude=51.4769 -XMP-exif:GPSLongitude=-0.0005 "$1"
}

magick -size 4400x1100 gradient:steelblue-orange -quality 80 lantern-harbour.jpg
tag lantern-harbour.jpg
magick -size 640x480 gradient:seagreen-khaki lantern-meadow.png
magick -size 640x480 gradient:navy-skyblue -quality 80 lantern-river.webp
magick -delay 20 -size 160x120 xc:crimson xc:gold xc:teal -loop 0 lantern-spin.gif
magick -size 2400x1600 gradient:purple-pink /tmp/lantern-orchard-source.png
heif-enc -q 60 -o lantern-orchard.heic /tmp/lantern-orchard-source.png >/dev/null
rm -f /tmp/lantern-orchard-source.png
tag lantern-orchard.heic
magick -size 800x600 gradient:sienna-wheat -quality 80 lantern-tower.jpg
magick -size 800x600 gradient:darkslategray-lightcyan -quality 80 lantern-square.jpg
magick -size 320x240 gradient:black-white -quality 80 lantern-discarded.jpg
ffmpeg -loglevel error -y -f lavfi -i testsrc=size=160x120:rate=10:duration=1 -c:v libx264 -pix_fmt yuv420p -movflags +faststart lantern-clip.mp4
