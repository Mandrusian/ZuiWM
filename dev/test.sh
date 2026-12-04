#!/bin/sh
# Sync to the x86_64 build host and run the test suite there (in its Docker, under Xvfb).
cd "$(dirname "$0")/.." || exit 1
HOST=${ZUI_HOST:-$(cat dev/host 2>/dev/null)}
[ -n "$HOST" ] || { echo "set ZUI_HOST or write user@host to dev/host" >&2; exit 1; }
rsync -a --delete --exclude target --exclude .git --exclude .superpowers --exclude docs ./ "$HOST:zuiwm/" || exit 1
exec ssh "$HOST" "cd zuiwm && docker build -q -t zui-dev dev >/dev/null && docker run --rm --init -v \$PWD:/src -v zui-target:/src/target -w /src zui-dev xvfb-run -a -s '-screen 0 1280x720x24 -noreset' dbus-run-session -- cargo test $* -- --test-threads=1"
