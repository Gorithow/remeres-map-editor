#!/bin/bash
# Headless GUI smoke test + screenshot under Xvfb.
# Usage: scripts/gui-screenshot.sh [map.otbm]
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MAP="${1:-/tmp/canary-sample/data-canary/world/canary.otbm}"
Xvfb :99 -screen 0 1400x900x24 >/tmp/xvfb.log 2>&1 &
XVFB=$!
sleep 2
DISPLAY=:99 timeout 25 "$ROOT/target/debug/rme-app" "$MAP" >/tmp/rme-app.log 2>&1 &
APP=$!
sleep 10
DISPLAY=:99 xwd -root -silent -out /tmp/rme-app.xwd
kill $APP 2>/dev/null || true
kill $XVFB 2>/dev/null || true
python3 - "$ROOT" <<'PY'
import struct
import sys
from PIL import Image

data = open('/tmp/rme-app.xwd', 'rb').read()
f = struct.unpack('>25I', data[:100])
header, width, height, bpl, red = f[0], f[4], f[5], f[12], f[14]
off = header + f[18] * 12
raw = data[off:off + bpl * height]
mode = 'BGRX' if red == 0x00ff0000 else 'RGBX'
Image.frombytes('RGBX', (width, height), raw, 'raw', mode, bpl).convert('RGB').save(
    sys.argv[1] + '/docs/gui-canary.png')
print('screenshot updated')
PY
