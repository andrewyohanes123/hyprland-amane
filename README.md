# hyprland-shell

A Material You desktop shell for Hyprland, built on [amane](https://github.com/MystiaFin/amane), styled after illogical-impulse.

- **Bar** (every monitor): workspaces, the app on that monitor, what's playing, date and time, tray, CPU temperature, Bluetooth, sound, network, battery, notifications, your profile (which opens the session dialog) and power. Over a fullscreen app, push the pointer to the top edge and the bar slides down; it hides again shortly after the pointer leaves.
- **Now playing** everywhere (bar, card, lock screen, desktop tile) shows Spotify when it's open, otherwise whichever MPRIS player is active.
- **Cards** under the bar: media player, calendar, Bluetooth (with a pairing agent), sound devices and per-app volume, network adapters with IP details, battery and power mode, power (performance mode, reboot and shut down, which ask for a second click), and tray menus.
- **Notification center**: quick toggles, volume and brightness sliders, a color-scheme switcher, and notifications grouped by app. It slides in from the right edge, and so do toasts, which show on the focused monitor.
- **Launcher**: Spotlight-style search over desktop files. Right-click an app to pin it or run one of its actions, such as Firefox's private window.
- **Clipboard history** (cliphist) and an **emoji picker** that types the emoji into the focused app.
- **Desktop tiles** for CPU (with temperature), RAM, disk usage, disk I/O, network, now playing and power (performance mode, reboot and shut down). Drag a tile to move it: it follows the pointer and the others make room. Right-click a tile to resize it (Small, Medium, Wide, Large) or remove it; Settings → Desktop turns each kind on or off, and its widget layout editor arranges every screen by clicking instead of dragging, or copies one screen's layout to all.
- **Wallpaper** (replaces hyprpaper): one image for every monitor, with optional per-monitor images, Fill/Fit/Stretch, and a crossfade. The color theme follows the wallpaper.
- **Lock screen** in the style of Windows 11: a big clock with now playing, then a sign-in view with blur, your avatar and a password field. Passwords are checked with PAM's `login` policy.
- **Shell Settings** window (`msg settings`, the gear in the notification center, or "Shell Settings" in the launcher). It covers your profile (picture and display name, shown on the bar, the session dialog and the lock screen), the color scheme, transparency (applied everywhere), the bar style (floating or docked), spacing and a switch for each of its items, wallpapers, the lock screen, and desktop tiles.

## Requirements

- Hyprland, NetworkManager, BlueZ, PipeWire (`pactl`), UPower, and logind (systemd-logind or elogind): suspend, hibernate, reboot and shut down run `loginctl`.
- `cliphist`, `wl-clipboard`, `wtype`, `curl`, and `fc-match` from fontconfig.
- Optional: `power-profiles-daemon` for power modes, `nm-connection-editor`, `hyprlock`.
- Fonts: run `scripts/setup-fonts.sh`, which installs Material Symbols Rounded and Rubik into `~/.local/share/fonts`. Color emoji come from Noto Color Emoji.

The shell is the notification daemon, the tray watcher and the wallpaper, so stop swaync, dunst, mako, waybar and hyprpaper before you start it.

## Build and run

```sh
cargo build --release
./target/release/hyprland-shell          # or: cargo install --path .
scripts/dev.sh                           # rebuild and restart on every save
```

amane is a pinned git dependency. Its CLI can't add other crates, so this project builds with plain cargo instead; amane's runtime and IPC work the same.

## Keybinds and IPC

`hyprland-shell msg <name> [arguments]` talks to the running shell:

| Call | Does |
|---|---|
| `launcher`, `clipboard`, `emoji`, `power`, `notifications` | toggle on the focused monitor |
| `toggle <media\|calendar\|bluetooth\|sound\|network\|battery\|powermenu>` | toggle a bar card |
| `close` | close whatever is open |
| `theme dark\|light\|toggle\|wallpaper` | color mode, or seed from the wallpaper |
| `theme variant <tonal-spot\|vibrant\|expressive\|…>` | Material scheme variant |
| `theme seed #rrggbb` | seed color |
| `tray`, `tray-menu <n>` | list tray items, open item *n*'s menu |
| `settings [profile\|appearance\|bar\|wallpaper\|lock\|desktop\|close]` | open the settings window (on a page), or close it |
| `tile add\|remove <cpu\|memory\|disk\|diskio\|network\|nowplaying\|power>` | put a tile on every monitor (first free cell), or take it off |
| `config <key> <value>` | `bar.floating`, `bar.spacing` (4 to 20), `bar.peek` (the bar over fullscreen apps), `bar.<item>` to show or hide an item (`workspaces`, `app`, `media`, `clock`, `tray`, `temperature`, `bluetooth`, `sound`, `network`, `battery`, `notifications`, `profile`, `power`), `opacity` (0.4 to 1), `dark`, `desktop_tiles`, `lock.show_media`, `lock.clock_24h`, `wallpaper.fit` |
| `wallpaper <path> [monitor]` | set the wallpaper for every monitor, or for one |
| `lock` | lock the session |
| `lock-preview [clock\|signin]` | show the lock screen without locking; it checks your password but never unlocks anything |

Hyprland (Lua config):

```lua
hl.bind("SUPER + Space", hl.dsp.exec_cmd("hyprland-shell msg launcher"))
hl.bind("SUPER + SHIFT + V", hl.dsp.exec_cmd("hyprland-shell msg clipboard"))
hl.bind("SUPER + period", hl.dsp.exec_cmd("hyprland-shell msg emoji"))
```

## Files

- Settings (theme, transparency, bar, wallpapers, lock screen, pins, tile layouts, Do Not Disturb, recent emoji): `~/.config/hyprland-shell/settings.json`. Changes are written about 0.4 s after the last one.
- Cache (cover art, tray icons, emoji images, clipboard thumbnails): `~/.cache/hyprland-shell/`
- `assets/emoji.tsv` is generated from Unicode's `emoji-test.txt` by `scripts/gen-emoji.py`.

Layer namespaces for Hyprland rules: `hs-bar` (also the bar that slides over fullscreen apps), `hs-overlay`, `hs-toasts`, `hs-desktop`, `hs-wallpaper`. Debug: `HS_TILES_ON_TOP=1` raises the desktop tiles above windows.

## Trying the lock screen safely

A lock screen with a bug can keep you out of your session, and killing the shell doesn't unlock it (that's deliberate, so crashing a locker can't bypass it). Before relying on it:

1. Run `hyprland-shell msg lock-preview`, type a wrong password, then the right one. The preview only reports whether PAM accepted the password.
2. Log in on another TTY (Ctrl+Alt+F3) and leave it there.
3. Run `hyprland-shell msg lock` and unlock: wrong password first, then the right one.
4. If you ever get stuck, switch to that TTY and run `loginctl terminate-session <id>` (`loginctl list-sessions` shows the id).
