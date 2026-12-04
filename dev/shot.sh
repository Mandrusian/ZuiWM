#!/bin/sh
# Inside the dev container: run a release ZuiWM with a few clients, then
# print memory use and save screenshots to target/shots/.
set -eu
cargo build --release -q
bin=$CARGO_TARGET_DIR/release/zuiwm
mkdir -p /src/target/shots /tmp/cfg
export XDG_CONFIG_HOME=/tmp/cfg
$bin & sleep 1
shot() { import -window root "/src/target/shots/$1.png"; }
echo "== idle"; /src/scripts/ram.sh
xterm -geometry 80x20+180+120 -title "Terminal" & sleep 1
xlogo -geometry 300x240+760+220 -title "A window with a rather long title" & sleep 1
notify-send "Welcome to ZuiWM" "Press Super for the app menu." ; sleep 1
shot desktop
xdotool key super; sleep 1
shot menu
echo "== with two apps and menu opened once"; /src/scripts/ram.sh
ls -l "$bin" | awk '{print "binary bytes:", $5}'
