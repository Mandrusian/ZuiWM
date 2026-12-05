# ZuiWM

Zui is water in Hokkien. ZuiWM is a light window manager for X11 (Xorg or XLibre), i made it because i hate how old and light WMs look, with all their dated textures, when minimalist is supposed to be the less textured one, so this is a modern looking one that stays light, think a modern IceWM.

One program does window borders, the panel with workspaces and a clock, the app menu, the tray and notifications, no GTK, no Qt, written in Rust.

It uses about 25MB of RAM together with the X server, that was measured in a virtual X server (Xvfb, 1280x720), real graphics drivers will use more, and i haven't measured it on real hardware yet.

## Install

On Kedi Linux:

```sh
sudo pisi add-repo kedi-testing https://kedi.repo.mandrusia.tech/pisi-index.xml.xz
sudo pisi install zuiwm
```

From source, you need Rust to build, and a 24-bit X server, `xinit`, `xauth` and `dbus-run-session` to run it, Inter (or DejaVu Sans) and Papirus icons make it look right:

```sh
make
sudo make install
```

Then from a TTY just run `startzui`, display managers also list it, the log is in `~/.local/state/zuiwm/session.log`.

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

`~/.config/zuiwm/config.toml`, every line is optional, and if you break the file it starts with the defaults and tells you why:

```toml
theme = "dark"        # or "light"
workspaces = 4        # 1 to 9
wallpaper = "/path/to/picture.jpg"  # or "none", leave it out for the default
terminal = "xterm"
font = "/usr/share/fonts/truetype/inter/Inter-Regular.ttf"

[keys]
close = "Alt+F4"
```

## Bugs i know about

It's 0.2.0, so: Super+1..9 doesn't work on AZERTY keyboards, only left click focuses a window, maximizing then fullscreening can restore the wrong size, and `notify-send --wait` can hang. A settings app (wifi, bluetooth and the rest) isn't made yet.

## Developing

`ZUI_HOST=user@host ./dev/test.sh` copies the tree to an x86_64 Linux box over SSH and runs the tests in Docker under Xvfb.

## License

GPL-3.0-or-later. The default wallpaper is a photo by Rudra Gupta on Unsplash, under the Unsplash License.
