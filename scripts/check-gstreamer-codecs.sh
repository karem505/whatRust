#!/bin/sh
# Verify the GStreamer elements WebKitGTK uses for WhatsApp voice notes
# (Ogg/Opus) and MP4/H.264 previews actually encode and decode.
#
# CI installs gstreamer1.0-tools and the base/good/bad/ugly/libav plugin sets
# first. The AppImage's AppRun hook adds the host plugin directory on distros
# that keep it outside Debian's default, so this catches a missing codec before
# a release ships a build whose voice notes or video previews are silent/black.
set -eu

missing=0
for element in \
  oggdemux oggmux opusdec opusenc \
  qtdemux h264parse avdec_h264 \
  audioconvert audioresample videoconvert; do
  if ! gst-inspect-1.0 "$element" >/dev/null 2>&1; then
    echo "missing GStreamer element: $element" >&2
    missing=1
  fi
done

encoder=x264enc
if ! gst-inspect-1.0 "$encoder" >/dev/null 2>&1; then
  encoder=avenc_h264
fi
if ! gst-inspect-1.0 "$encoder" >/dev/null 2>&1; then
  echo "missing GStreamer H.264 encoder (x264enc or avenc_h264)" >&2
  missing=1
fi

[ "$missing" -eq 0 ] || exit 1

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Voice notes: encode and decode Ogg/Opus.
gst-launch-1.0 -q audiotestsrc num-buffers=16 ! \
  audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! \
  opusenc ! oggmux ! filesink location="$tmp/voice.ogg"
gst-launch-1.0 -q filesrc location="$tmp/voice.ogg" ! \
  oggdemux ! opusdec ! audioconvert ! fakesink

# Video previews: encode and decode MP4/H.264.
gst-launch-1.0 -q videotestsrc num-buffers=8 ! \
  video/x-raw,width=64,height=64,framerate=15/1,format=I420 ! \
  "$encoder" ! h264parse ! mp4mux ! filesink location="$tmp/preview.mp4"
gst-launch-1.0 -q filesrc location="$tmp/preview.mp4" ! \
  qtdemux ! h264parse ! avdec_h264 ! videoconvert ! fakesink

echo "GStreamer Ogg/Opus and MP4/H.264 playback OK"
