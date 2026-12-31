# Changelog

All notable changes to this project are documented here, in
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.
Versioning follows [Semantic Versioning](https://semver.org/) once the
first tagged release ships.

## [Unreleased]

### Added
- `ErrQueryTimeout`: the `Query*` methods give up after a second instead
  of blocking forever on a terminal that never replies.
- `Parser.Pending` and `Parser.Flush`, for telling a lone Escape press from
  the start of a sequence. `Terminal` uses them; a host driving `Parser`
  directly has to.
- `ModeReportEvent` and `Terminal.QueryMode`, for asking whether the
  terminal has a mode.
- `DCSEvent` and `APCEvent`. These replies used to arrive as typed keys.
- Kitty keyboard protocol and modifyOtherKeys reports, with
  `KeyEvent.Action` for repeats and releases.
- `EnableMousePixels`, and `MouseEvent.Pixels` to say which unit a position
  is in.
- Size limits on sequences and pastes (`parser.MaxCSI`, `MaxString`,
  `MaxPaste`). An unterminated sequence used to be buffered and rescanned
  forever. `PasteEvent.Truncated` marks a paste that was cut.
- A Rust version, in `rust/` (package `leak-term`, library `leak`), and
  `testdata/`, the cases both versions have to pass.
- `ButtonWheelLeft`, `ButtonWheelRight`, `ButtonBack`, `ButtonForward`.

### Fixed
- Pressing Escape produced no event until the next key, which then arrived
  as Alt+key. Alt+`[`, Alt+`O` and Alt+`]` got stuck the same way, and
  Alt+`]` swallowed everything typed after it.
- F1-F4 and Shift-Tab were dropped, and unnamed keys such as F13 were
  reported as Escape.
- Alt+Backspace, Alt+Enter and similar came out as raw control runes, and
  Escape followed by an arrow key as garbage text.
- Horizontal scrolling was reported as `ButtonWheelDown`, the back and
  forward buttons as left and middle clicks, and motion with no button
  held as `MouseDrag`.
- `Close` left the background reader blocked on the terminal, where it
  swallowed the next input typed after it.
- `Close` left the alternate screen even if it was never entered, which
  moves the cursor. It is also now safe to call twice.
- `Query*` methods discarded typing and resizes that arrived while waiting;
  `ReadEvent` now returns them afterwards.
- A burst of resizes dropped the latest size and kept stale ones.
- `MakeRaw` after `MakeCbreak`, or the reverse, silently did nothing.
- OSC arguments are also stripped of C1 control characters.

## [0.1.0] - 2026-09-04

### Added
- `InsertLines`, `DeleteLines`, `EraseChars`, `SetScrollRegion`
  (DECSTBM), `ResetScrollRegion`.
- Structured `DeviceAttributesEvent` parsing — `Secondary` and `Params`
  alongside the raw reply string.
- Synchronized-output helpers on `Terminal`: `BeginSyncUpdate`,
  `EndSyncUpdate`, `SyncUpdate`.
- `ColorEvent` and OSC 10/11 reply parsing. `QueryForegroundColor` /
  `QueryBackgroundColor` on `Terminal` now actually resolve instead of
  sending a query nothing ever answers.

### Fixed
- Every DEC private-mode CSI sequence (alt screen, mouse tracking,
  bracketed paste, focus reporting, cursor hide/show, synchronized
  output) was broken — `'?'` in a non-final CSI parameter position
  rendered as its decimal codepoint instead of the literal character,
  so e.g. alt-screen-enable came out as `\x1b[63;1049h`, which no
  terminal recognizes.
- `Modifier` bitmask constants: `ModShift` was `2`, not `1` — an `iota`
  off-by-one wasted bit 0.
- Ctrl-C and Ctrl-D produced identical events (`Rune: 0`, no way to
  tell them apart). Every Ctrl+letter now maps consistently to its
  base rune with `ModCtrl` set.
- `ReadEvent` could miss a resize delivered while nothing was being
  typed — a blocked `Read` isn't reliably interrupted by SIGWINCH
  under Go's runtime-integrated poller. Input now flows through a
  background reader goroutine so `ReadEvent`/`TryReadEvent` can select
  across resize and input instead of sequentially blocking then
  checking.
- `TryReadEvent` never actually read from the terminal — it only
  checked already-buffered state, so a standalone poll loop never saw
  new input at all.
- `SetTitle`/OSC arguments are sanitized to strip control bytes,
  closing an escape-sequence injection vector via untrusted title text.
- `atoi` no longer silently overflows via wraparound on a
  pathologically long digit run from a corrupted or hostile terminal
  reply.

[Unreleased]: https://github.com/dominionthedev/leak/compare/v0.1.0...main
[0.1.0]: https://github.com/dominionthedev/leak/releases/tag/v0.1.0
