# Local patches to amane

This is amane at upstream commit `544cbfc23af37f84ac237cd9bec53173981772b3`
(<https://github.com/MystiaFin/amane>, MIT, see `LICENSE`), with the changes
below. Upstream is on hiatus and isn't taking pull requests, so the shell builds
against this copy through `[patch]` in the top-level `Cargo.toml`. Only
`Cargo.toml` (without its `[workspace]` section), `src/` and `LICENSE` were
copied. Every changed spot is marked `hyprland-shell patch`.

## 1. Lock screens open before `locked` (`src/wayland/lock.rs`)

amane created the lock surfaces only once the compositor answered `locked`.
Hyprland does it the other way round: it waits for a lock frame on every
monitor before sending `locked` ("Sending locked after a 5 second timeout. This
happens when we failed to render a lock frame from the client for every
output."). Each side waited for the other, so locking showed Hyprland's
"the lock app died" screen for about 5 seconds.

Now `start_lock_if_asked` opens a lock surface on every monitor right after
asking for the lock, which is also what the ext-session-lock protocol expects.
`locked()` still calls `open_lock`, which skips monitors that already have one.

## 2. No redraw for a configure that keeps the size (`src/wayland/surface.rs`)

`OpenWindow::resize` redrew on every configure. Hyprland re-configures every
layer on a monitor whenever one of them maps or unmaps, so each popup opening or
closing repainted every window (both full-screen wallpapers, desktop tiles, bars,
toasts), and the popup's own animation got a frame only every 100 ms or so.
A window that has drawn before now just commits when the size didn't change.

## 3. After an unlock (`src/services/lock.rs`, `src/wayland/lock.rs`)

`Lock::unlocked()` is public, so the shell can notice an unlock and hand
keyboard focus back to the window under the pointer.

When the session unlocks, every window's pending frame request is cleared and
all windows redraw. The compositor drew nothing but the lock screen while
locked, so a frame callback asked for during the lock might never arrive, and
the window waiting for it would never draw again.

## 4. Hidden windows never draw (`src/wayland/surface.rs`, `src/wayland/redraw.rs`)

A hidden layer window is unmapped by attaching no buffer. Hyprland still sends
configures to such layers when it re-arranges a monitor (after an unlock, for
example), and `resize` then set a size and redrew, and drawing attached a
buffer: the hidden window was mapped again. For the shell's full-screen popup
layer that meant an invisible window on top of everything that swallowed every
click. A hidden window now ignores configures and never draws; showing it again
commits and gets a fresh configure, as before.
