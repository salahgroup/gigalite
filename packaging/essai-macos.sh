#!/bin/bash
set -euo pipefail
dmg=$1
out=$2
mkdir -p "$out"
out=$(cd "$out" && pwd)
vol=$(mktemp -d)
work=$(mktemp -d)
uname -m
sw_vers
hdiutil attach "$dmg" -mountpoint "$vol" -nobrowse -quiet
cp -R "$vol/GigaLite.app" /Applications/
hdiutil detach "$vol" -quiet
app=/Applications/GigaLite.app
exe=$app/Contents/MacOS/gigalite
lipo -info "$exe"
codesign --verify --deep --strict "$app"
"$exe" --version
db=$work/demo.db
sqlite3 "$db" "CREATE TABLE clients(id INTEGER PRIMARY KEY, nom TEXT NOT NULL, solde REAL);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200000) INSERT INTO clients SELECT i,'Client '||i,i%1000/3.0 FROM n;"
open "$app" --args -t clients "$db"
sleep 12
pid=$(pgrep -x gigalite)
trap 'kill "$pid" 2>/dev/null || true' EXIT
screencapture -x "$out/1-donnees.png" || true
keys() { osascript -e "tell application \"System Events\" to $1" || true; sleep 2; }
keys 'keystroke "3" using command down'
pos=$(osascript -e 'tell application "System Events" to get position of window 1 of process "gigalite"')
osascript -l JavaScript - $((${pos%%,*} + 420)) $((${pos##*, } + 284)) <<'J'
ObjC.import('CoreGraphics');
function run(a) {
  const p = $.CGPointMake(Number(a[0]), Number(a[1]));
  for (const t of [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
    $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), t, p, $.kCGMouseButtonLeft));
    delay(0.2);
  }
}
J
sleep 1
keys "keystroke \"UPDATE clients SET nom='Mac' WHERE id<=150000;\""
keys 'key code 36 using command down'
sleep 3
keys 'keystroke "s" using command down'
screencapture -x "$out/2-sql.png" || true
sqlite3 "$db" "SELECT count(*) FROM clients WHERE nom='Mac'; PRAGMA integrity_check;" | tee "$out/base.txt"
grep -qx 150000 "$out/base.txt"
grep -qx ok "$out/base.txt"
ps -o %cpu,rss,command -p "$pid" | tee "$out/etat.txt"
kill -0 "$pid"
