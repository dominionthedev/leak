package leak

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"testing"
	"time"

	"github.com/dominionthedev/leak/event"
	"golang.org/x/sys/unix"
)

// openPTY returns a Terminal on the slave side of a new pseudo-terminal,
// and the master side, which plays the emulator.
func openPTY(t *testing.T) (*Terminal, *os.File, string) {
	t.Helper()
	master, err := os.OpenFile("/dev/ptmx", os.O_RDWR|unix.O_NOCTTY, 0)
	if err != nil {
		t.Skipf("no pseudo-terminals: %v", err)
	}
	t.Cleanup(func() { master.Close() })
	fd := int(master.Fd())
	if err := unix.IoctlSetPointerInt(fd, unix.TIOCSPTLCK, 0); err != nil {
		t.Fatal(err)
	}
	n, err := unix.IoctlGetInt(fd, unix.TIOCGPTN)
	if err != nil {
		t.Fatal(err)
	}
	name := fmt.Sprintf("/dev/pts/%d", n)
	slave, err := os.OpenFile(name, os.O_RDWR|unix.O_NOCTTY, 0)
	if err != nil {
		t.Fatal(err)
	}
	return newTestTerminal(t, slave), master, name
}

func lflag(t *testing.T, f *os.File) uint32 {
	t.Helper()
	attr, err := unix.IoctlGetTermios(int(f.Fd()), unix.TCGETS)
	if err != nil {
		t.Fatal(err)
	}
	return attr.Lflag
}

// readFor returns what the emulator side receives until it sees until.
func readFor(t *testing.T, master *os.File, until string) []byte {
	t.Helper()
	var got []byte
	buf := make([]byte, 256)
	for !bytes.Contains(got, []byte(until)) {
		n, err := master.Read(buf)
		if err != nil {
			t.Fatalf("after %q: %v", got, err)
		}
		got = append(got, buf[:n]...)
	}
	return got
}

func TestLoneEscapeIsDelivered(t *testing.T) {
	term, master, _ := openPTY(t)
	if err := term.MakeRaw(); err != nil {
		t.Fatal(err)
	}
	want := event.KeyEvent{Key: event.KeyEscape}

	master.Write([]byte("\x1b"))
	if ev, err := term.ReadEvent(); err != nil || ev != want {
		t.Fatalf("ReadEvent = %#v, %v", ev, err)
	}

	master.Write([]byte("\x1b"))
	for deadline := time.Now().Add(2 * time.Second); ; time.Sleep(time.Millisecond) {
		ev, ok, err := term.TryReadEvent()
		if ok && err == nil && ev == want {
			break
		}
		if ok || err != nil || time.Now().After(deadline) {
			t.Fatalf("TryReadEvent = %#v, %v, %v", ev, ok, err)
		}
	}

	// A sequence split just after the ESC is still one key.
	master.Write([]byte("\x1b"))
	time.Sleep(5 * time.Millisecond)
	master.Write([]byte("[A"))
	if ev, err := term.ReadEvent(); err != nil || ev != (event.KeyEvent{Key: event.KeyUp}) {
		t.Fatalf("split arrow = %#v, %v", ev, err)
	}
}

func TestQueryKeepsOtherInput(t *testing.T) {
	term, master, _ := openPTY(t)
	if err := term.MakeRaw(); err != nil {
		t.Fatal(err)
	}
	master.Write([]byte("a\x1b[3;7Rb"))
	row, col, err := term.QueryCursor()
	if err != nil || row != 3 || col != 7 {
		t.Fatalf("QueryCursor = %d, %d, %v", row, col, err)
	}
	for _, want := range "ab" {
		ev, err := term.ReadEvent()
		if err != nil || ev != (event.KeyEvent{Key: event.KeyRune, Rune: want}) {
			t.Fatalf("got %#v, %v; want %q", ev, err, want)
		}
	}
}

func TestQueryTimesOutWithoutReply(t *testing.T) {
	term, _, _ := openPTY(t)
	if err := term.MakeRaw(); err != nil {
		t.Fatal(err)
	}
	if _, _, _, err := term.QueryBackgroundColor(); !errors.Is(err, ErrQueryTimeout) {
		t.Fatalf("err = %v, want ErrQueryTimeout", err)
	}
}

func TestSwitchingBetweenRawAndCbreak(t *testing.T) {
	term, _, _ := openPTY(t)
	orig := lflag(t, term.f)

	for _, step := range []struct {
		name string
		do   func() error
		isig bool
	}{
		{"cbreak", term.MakeCbreak, true},
		{"cbreak to raw", term.MakeRaw, false},
		{"raw to cbreak", term.MakeCbreak, true},
	} {
		if err := step.do(); err != nil {
			t.Fatalf("%s: %v", step.name, err)
		}
		if got := lflag(t, term.f)&unix.ISIG != 0; got != step.isig {
			t.Errorf("%s: signals enabled = %v, want %v", step.name, got, step.isig)
		}
	}
	if err := term.Restore(); err != nil {
		t.Fatal(err)
	}
	if got := lflag(t, term.f); got != orig {
		t.Errorf("after Restore lflag = %#x, want %#x", got, orig)
	}
}

func TestCloseLeavesAltScreenOnlyIfEntered(t *testing.T) {
	for _, entered := range []bool{false, true} {
		term, master, name := openPTY(t)
		// Hold the slave open so its output survives Close.
		hold, err := os.OpenFile(name, os.O_RDWR|unix.O_NOCTTY, 0)
		if err != nil {
			t.Fatal(err)
		}
		defer hold.Close()
		if entered {
			if err := term.EnterAltScreen(); err != nil {
				t.Fatal(err)
			}
		}
		if err := term.Close(); err != nil {
			t.Fatal(err)
		}
		if err := term.Close(); err != nil {
			t.Errorf("second Close: %v", err)
		}
		got := readFor(t, master, "\x1b[0m")
		if left := bytes.Contains(got, []byte("\x1b[?1049l")); left != entered {
			t.Errorf("entered=%v: Close wrote %q", entered, got)
		}
	}
}

// Input typed after Close belongs to whoever reads the tty next.
func TestCloseStopsConsumingInput(t *testing.T) {
	term, master, name := openPTY(t)
	if err := term.MakeRaw(); err != nil {
		t.Fatal(err)
	}
	next, err := os.OpenFile(name, os.O_RDWR|unix.O_NOCTTY, 0)
	if err != nil {
		t.Fatal(err)
	}
	defer next.Close()
	time.Sleep(20 * time.Millisecond) // let the reader block
	term.Close()
	time.Sleep(20 * time.Millisecond)

	master.Write([]byte("ls\n"))
	got := make(chan string, 1)
	go func() {
		buf := make([]byte, 16)
		n, _ := next.Read(buf)
		got <- string(buf[:n])
	}()
	select {
	case s := <-got:
		if s != "ls\n" {
			t.Fatalf("next reader got %q", s)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("input typed after Close was swallowed")
	}
}

func TestQueryMode(t *testing.T) {
	const da = "\x1b[?62c"
	for _, tt := range []struct {
		name, reply string
		want        event.ModeState
	}{
		{"supported", "\x1b[?2026;2$y" + da, event.ModeReset},
		{"not supported", "\x1b[?2026;0$y" + da, event.ModeUnknown},
		{"question ignored", da, event.ModeUnknown},
	} {
		t.Run(tt.name, func(t *testing.T) {
			term, master, _ := openPTY(t)
			if err := term.MakeRaw(); err != nil {
				t.Fatal(err)
			}
			go func() {
				readFor(t, master, "\x1b[c")
				master.Write([]byte("a" + tt.reply))
			}()
			got, err := term.QueryMode(2026)
			if err != nil || got != tt.want {
				t.Fatalf("got %v, %v; want %v", got, err, tt.want)
			}
			if ev, _, _ := term.TryReadEvent(); ev != (event.KeyEvent{Key: event.KeyRune, Rune: 'a'}) {
				t.Fatalf("typing during the query: %#v", ev)
			}
			if ev, ok, _ := term.TryReadEvent(); ok {
				t.Fatalf("left over: %#v", ev)
			}
		})
	}
}

func TestMousePixelsAreMarked(t *testing.T) {
	term, master, _ := openPTY(t)
	if err := term.MakeRaw(); err != nil {
		t.Fatal(err)
	}
	for _, step := range []struct {
		do     func() error
		pixels bool
	}{{term.EnableMouse, false}, {term.EnableMousePixels, true}, {term.DisableMousePixels, false}} {
		if err := step.do(); err != nil {
			t.Fatal(err)
		}
		master.Write([]byte("\x1b[<0;5;6M"))
		ev, err := term.ReadEvent()
		if me, ok := ev.(event.MouseEvent); err != nil || !ok || me.Pixels != step.pixels {
			t.Fatalf("got %#v, %v; want Pixels = %v", ev, err, step.pixels)
		}
	}
	// Turning pixels off must leave SGR cell reporting on.
	out := readFor(t, master, "\x1b[?1016l\x1b[?1000h\x1b[?1002h\x1b[?1006h")
	if !bytes.Contains(out, []byte("\x1b[?1016h")) {
		t.Errorf("wrote %q", out)
	}
}
