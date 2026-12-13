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

## 5. The end of a drag (`src/input/target.rs`, `src/input/pointer.rs`, `src/widgets/rectangle/targets.rs`, `src/wayland/pointer.rs`)

`on_drag` reported every move but never the release, so the desktop tiles had to
guess when a drag was over (a 400 ms pause) and saved their layout on every cell
they crossed. `Rectangle::on_drag_end` now runs once when a drag that started on
the rectangle ends: when the left button is let go, or when the pointer leaves the
window mid-drag. Like `on_drag`, it reaches the target by its position in the
frame's target list, so a widget that wants it should keep its targets in a stable
order while the drag lasts.

## 6. Color emoji in text (`src/graphics/emoji.rs`, `src/graphics/renderer/text.rs`, `src/widgets/text/lines.rs`, `src/graphics/font.rs`, `src/graphics/image.rs`)

Text was drawn one letter at a time from outlines. A color emoji font like Noto
Color Emoji has no outlines, so the fallback found the monochrome Noto Emoji
instead. Emoji made of several letters fell apart: a skin tone showed as a
hatched square, a family as three people, a flag as two boxed letters, a keycap
as a digit and a box. Invisible letters that only steer layout (zero-width
spaces, direction marks and isolates, as WhatsApp Web puts around names) showed
as boxes too.

Text is now split into letters and emoji sequences (variation selectors, skin
tones, keycaps, tag flags, joined people, regional-indicator pairs). Each sequence
is shaped with the installed color emoji font into the one glyph the font has for
it. That glyph is drawn as an image, from color bitmaps or color outlines rendered
by swash at the text's pixel size. The pictures are cached and never dropped,
because the GPU tells images apart by address. Variation selectors are left out
before shaping, since swash keeps one the font can't map as a missing glyph, and
that stops ligatures like keycaps. A sequence the color font lacks falls back to
its first letter as text. Invisible layout letters take no room. Plain ASCII text
skips all of this.
