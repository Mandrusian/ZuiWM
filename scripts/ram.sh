#!/bin/sh
# Print the memory (PSS, shared pages divided fairly) of the X server and ZuiWM.
total=0
for name in Xorg X Xlibre Xvfb zuiwm; do
    for pid in $(pgrep -x "$name"); do
        kb=$(awk '/^Pss:/ {print $2}' "/proc/$pid/smaps_rollup" 2>/dev/null)
        [ -n "$kb" ] || { echo "$name ($pid): not readable, try as root"; continue; }
        echo "$name ($pid): $((kb / 1024)) MB"
        total=$((total + kb))
    done
done
echo "total: $((total / 1024)) MB"
