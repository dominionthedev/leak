# leak

**leak** is a library for interacting with and controlling the terminal: raw
mode, escape sequences, and input as typed events.

The package is `leak-term` and the library is `leak`:

```bash
cargo add leak-term
```

```rust,no_run
use leak::{Event, KeyCode, Terminal};

fn main() -> std::io::Result<()> {
    let mut term = Terminal::open()?;
    term.enable_raw()?;
    term.enter_alt_screen()?;
    term.send(leak::ansi::cursor_position(2, 2))?;
    term.send("Press q to quit")?;

    loop {
        if let Event::Key(key) = term.read_event()? {
            if key.code == KeyCode::Char('q') {
                return Ok(()); // dropping `term` restores the terminal
            }
        }
    }
}
```

- `Terminal`: raw and cbreak modes, events, queries, resize, and modes such
  as the alternate screen and mouse tracking. Unix only.
- `ansi`: the sequences themselves. Nothing is allocated; write them
  anywhere.
- `Parser`: bytes to events, with no I/O, on every platform.

There is also a [Go version](https://github.com/dominionthedev/leak) in the
same repository. The two run the same test cases.

## License

MIT
