# ZuiWM

Zui is water in Hokkien. ZuiWM is a light window manager for X11 (Xorg or XLibre), kind of a modern version of the old light WMs.

One program does the window borders, the panel with workspaces and a clock, the app menu, the tray and notifications. It's written in Rust.

It uses about 25MB of RAM together with the X server, measured in a virtual X server (Xvfb, 1280x720). Real graphics drivers will use more, and I haven't measured it on real hardware yet.

## Install

On Kedi Linux:

```sh
sudo pisi add-repo kedi-testing https://kedi.repo.mandrusia.com/pisi-index.xml.xz
sudo pisi install zuiwm
```

From source, you need Rust to build it, and a 24-bit X server, `xinit`, `xauth` and `dbus-run-session` to run it. Inter (or DejaVu Sans) and Papirus icons make it look right. To build and install:

```sh
make
sudo make install
```

Then just run `startzui` from a TTY. Display managers list it too. The log is in `~/.local/state/zuiwm/session.log`.

Drag any edge or corner of a window to resize it.

## Shortcuts

| Keys | Action | Config name |
|---|---|---|
| Super (tap) | App menu | `menu` |
| Super+Return | Terminal | `terminal` |
| Super+q | Close window | `close` |
| Super+Up / Super+Down | Maximize / minimize | `maximize` / `minimize` |
| Alt+Tab | Next window | `cycle` |
| Super+1..9 | Switch workspace | `workspace_1`.. |
| Super+Shift+1..9 | Send window to workspace | `send_1`.. |
| Super+Shift+e | Log out | `quit` |
| Super+left drag / Super+right drag | Move / resize | |

## Config

It lives in `~/.config/zuiwm/config.toml`. Every line is optional, and if you break the file it starts with the defaults and tells you why:

```toml
theme = "dark"        # or "light"
workspaces = 4        # 1 to 9
wallpaper = "/path/to/picture.jpg"  # or "none", leave it out for the default
terminal = "xterm"
font = "/usr/share/fonts/truetype/inter/Inter-Regular.ttf"

[keys]
close = "Alt+F4"
```

## Bugs I know about

It's 0.2.0, so: Super+1..9 doesn't work on AZERTY keyboards, only left click focuses a window, maximizing then fullscreening can restore the wrong size, and `notify-send --wait` can hang. A settings app (Wi-Fi, Bluetooth and the rest) hasn't been made yet.

## Developing

`ZUI_HOST=user@host ./dev/test.sh` copies the tree to an x86_64 Linux box over SSH and runs the tests in Docker under Xvfb.

## License

GPL-3.0. The default wallpaper is a photo by Rudra Gupta on Unsplash, under the Unsplash License.
