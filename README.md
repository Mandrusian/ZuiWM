# ZuiWM

A light, modern, minimalist window manager for X11 (Xorg or XLibre). Zui is water in Hokkien.

One program gives you window decorations, a panel with workspaces and a clock, an app menu, a system tray and notifications. No GTK, no Qt.

## Memory

Measured with `scripts/ram.sh` (PSS, release build) in a virtual X server, Xvfb, at 1280x720: ZuiWM 13 to 14 MB, X server 12 MB, 25 to 26 MB together. A real Xorg with graphics drivers will use more. Not yet measured on real hardware.

## Install

Build needs Rust. Running needs a 24-bit X server, `xinit`, `xauth` and `dbus-run-session`. Inter (or DejaVu Sans) and the Papirus icon theme are recommended.

```sh
make
sudo make install
```

From a text console:

```sh
startzui
```

The log is in `~/.local/state/zuiwm/session.log`. Display managers list ZuiWM as an X session.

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

`~/.config/zuiwm/config.toml`, every line optional:

```toml
theme = "dark"        # or "light"
workspaces = 4        # 1 to 9
terminal = "xterm"
font = "/usr/share/fonts/truetype/inter/Inter-Regular.ttf"

[keys]
close = "Alt+F4"
```

If the file is broken, ZuiWM starts with the defaults and tells you why.

## Developing

`./dev/test.sh` copies the tree to an x86_64 Linux host over SSH (`ZUI_HOST`) and runs the tests in Docker under Xvfb.

## License

GPL-3.0-or-later.
