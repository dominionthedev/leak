# Shared test cases

leak exists in Go and in Rust. The two may differ in API, but never in
bytes or in what they make of them, so both run these files. A change in
behavior starts here.

In JSON strings that hold terminal bytes, each character U+0000-U+00FF is
one byte, so `é` typed by a user is `\u00c3\u00a9`. Everything else is
ordinary text.

## input.json: bytes from the terminal → events

- `in`: the reads, in order. Splitting them differently must not matter.
- `flush`: the escape timeout passed after the last read.
- `pixels`: the terminal was told to report the mouse in pixels.
- `events`: the result, one line per event:

| Event | Written as |
|---|---|
| Key | `key [shift+][alt+][ctrl+][meta+]<name or character> [repeat\|release]` |
| Mouse | `mouse <press\|release\|drag\|motion> [mods+]<button> <x>,<y>[px]` |
| Paste | `paste <text>` |
| Focus | `focus in`, `focus out` |
| Cursor position | `cursor <row>,<col>` |
| Device attributes | `da <primary\|secondary> <params>` |
| Color | `color <10\|11> <r>/<g>/<b>`, in hex |
| Mode report | `mode [?]<mode> <unknown\|set\|reset\|permanently-set\|permanently-reset>` |
| DCS, APC | `dcs <data>`, `apc <data>` |

## output.json: instructions → bytes

`call` names an instruction and its arguments, `out` is what it writes.
