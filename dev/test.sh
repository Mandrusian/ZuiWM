#!/bin/sh
# Run the test suite inside the Linux dev container.
cd "$(dirname "$0")/.." || exit 1
exec container run --rm -c 6 -m 6G -v "$PWD":/src -w /src zui-dev xvfb-run -a -s "-screen 0 1280x720x24" dbus-run-session -- cargo test "$@" -- --test-threads=1
