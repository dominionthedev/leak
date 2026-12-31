# leak

[![CI](https://github.com/dominionthedev/leak/actions/workflows/ci.yml/badge.svg)](https://github.com/dominionthedev/leak/actions/workflows/ci.yml)

**leak** is a library for interacting with and controlling the terminal, in
Go and in [Rust](./rust). The two are native versions of the same thing and
run the same [test cases](./testdata). This page is about the Go one.

## What it does

1. **termios control** — raw / cbreak, restore, size
2. **Instruction emission** — CSI, OSC and other sequences that tell the emulator what to do
3. **Understanding the terminal** — parse the replies and input the emulator sends back
4. **Mode management** — alternate screen, mouse tracking, bracketed paste, focus reporting, etc.

## Install

```bash
go get github.com/dominionthedev/leak@latest
```

## Quick example

```go
package main

import (
    "fmt"
    "os"

    "github.com/dominionthedev/leak"
    "github.com/dominionthedev/leak/event"
)

func main() {
    t, err := leak.Open()
    if err != nil {
        panic(err)
    }
    defer t.Close()

    _ = t.MakeRaw()
    _ = t.EnterAltScreen()
    _ = t.HideCursor()
    _ = t.Clear()
    _ = t.SetTitle("hello from leak")

    _ = t.MoveTo(2, 2)
    _ = t.Print("Press q to quit")

    for {
        ev, err := t.ReadEvent()
        if err != nil {
            break
        }
        if k, ok := ev.(event.KeyEvent); ok {
            if k.Rune == 'q' {
                break
            }
            fmt.Fprintf(os.Stderr, "key: %v\n", k)
        }
    }
}
```

## Package layout

```
leak/
├── terminal.go     // main Terminal type
├── termios/        // raw mode, restore, size, /dev/tty
├── ansi/           // sequence builders (CSI, OSC, modes…)
├── parser/         // bytes → Event
├── event/          // Key, Mouse, Paste, Focus, CursorPosition…
├── testdata/       // cases both versions have to pass
└── rust/           // the Rust version
```

## Contributing

See [CONTRIBUTING.md](./CONTRIBUTING.md). [CHANGELOG.md](./CHANGELOG.md)
tracks notable changes.

## License

MIT - See [LICENSE](./LICENSE)
