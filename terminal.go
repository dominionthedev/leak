package leak

import (
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"sync"
	"syscall"
	"time"

	"github.com/dominionthedev/leak/ansi"
	"github.com/dominionthedev/leak/event"
	"github.com/dominionthedev/leak/parser"
	"github.com/dominionthedev/leak/termios"
)

const (
	// escapeTimeout is how long an ambiguous ESC prefix may wait for the
	// rest of a sequence before it is taken to be a keypress. See
	// parser.Parser.Pending.
	escapeTimeout = 50 * time.Millisecond

	// queryTimeout is how long a query waits for the terminal's reply.
	queryTimeout = time.Second
)

// ErrQueryTimeout is returned by the Query methods when the terminal
// doesn't reply, which is how a terminal that doesn't support a query
// behaves.
var ErrQueryTimeout = errors.New("leak: terminal did not reply to query")

// Terminal is the main handle for interacting with and controlling
// the terminal emulator the process is attached to.
type Terminal struct {
	f         *os.File // usually /dev/tty
	fd        int
	orig      *termios.State
	parser    *parser.Parser
	mu        sync.Mutex
	raw       bool // in raw or cbreak mode
	cbreak    bool // which of the two
	closed    bool
	altScreen bool
	mouse     bool
	pixels    bool
	paste     bool
	focus     bool

	// resize handling
	winchCh   chan os.Signal
	resizeCh  chan event.ResizeEvent
	stopWinch chan struct{}
	winchOnce sync.Once

	// input reading — a single background goroutine owns the only
	// blocking Read on f and feeds raw chunks through readCh, so
	// ReadEvent/TryReadEvent can select across input and resize instead
	// of sequentially blocking on Read. See readLoop for why.
	readCh    chan []byte
	readErrMu sync.Mutex
	readErr   error
	wake      *os.File // closed by Close to stop readLoop

	lastFeed time.Time     // when the parser last got input
	queued   []event.Event // read during a query, not yet returned
}

// Open opens the controlling terminal (/dev/tty) and prepares it for
// interaction. The terminal is left in its original mode until MakeRaw
// or MakeCbreak is called.
func Open() (*Terminal, error) {
	f, err := termios.OpenTTY()
	if err != nil {
		// fallback to stdin if /dev/tty is unavailable
		f = os.Stdin
		if !termios.IsTerminal(int(f.Fd())) {
			return nil, fmt.Errorf("leak: neither /dev/tty nor stdin is a terminal")
		}
	}

	return newTerminal(f)
}

// newTerminal wraps an already-open terminal and starts reading from it.
func newTerminal(f *os.File) (*Terminal, error) {
	wakeR, wakeW, err := os.Pipe()
	if err != nil {
		return nil, fmt.Errorf("leak: %w", err)
	}
	t := &Terminal{
		f:         f,
		fd:        int(f.Fd()),
		parser:    parser.New(),
		resizeCh:  make(chan event.ResizeEvent, 4),
		stopWinch: make(chan struct{}),
		readCh:    make(chan []byte, 4),
		wake:      wakeW,
	}
	go t.readLoop(wakeR)
	return t, nil
}

// Close restores the original terminal state, stops reading input and
// watching for resizes, and closes the file if we opened /dev/tty
// ourselves. A blocked ReadEvent returns an error. Closing again is a
// no-op.
// TODO: update Terminal to have a State type of map for all actions that has been performed
// and modes that has been enabled(or something like that) so Close() can know what to do
func (t *Terminal) Close() error {
	t.mu.Lock()
	defer t.mu.Unlock()

	if t.closed {
		return nil
	}
	t.closed = true
	t.stopWinchLocked()
	t.wake.Close()

	// best-effort leave modes we may have enabled, before the terminal
	// goes back to echoing the reports they produce
	t.writeLocked(ansi.MousePixels(false))
	t.writeLocked(ansi.MouseTracking(false))
	t.writeLocked(ansi.BracketedPaste(false))
	t.writeLocked(ansi.FocusReporting(false))
	if t.altScreen {
		// Only if entered: leaving it also restores the saved cursor
		// position, which moves the cursor even from the normal screen.
		t.writeLocked(ansi.AltScreen(false))
	}
	t.writeLocked(ansi.CursorShow())
	t.writeLocked(ansi.Reset())

	var first error
	if t.orig != nil {
		if err := t.orig.Restore(); err != nil && first == nil {
			first = err
		}
		t.orig = nil
		t.raw = false
	}

	if t.f != os.Stdin && t.f != os.Stdout {
		if err := t.f.Close(); err != nil && first == nil {
			first = err
		}
	}
	return first
}

// Fd returns the underlying file descriptor.
func (t *Terminal) Fd() int { return t.fd }

// --- 1. termios control ---

// MakeRaw switches the terminal to raw mode and starts watching for resizes.
func (t *Terminal) MakeRaw() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.raw && !t.cbreak {
		return nil
	}
	st, err := termios.MakeRaw(t.fd)
	if err != nil {
		return err
	}
	t.enteredModeLocked(st, false)
	t.startWinchLocked()
	return nil
}

// MakeCbreak switches the terminal to cbreak mode and starts watching for resizes.
func (t *Terminal) MakeCbreak() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.raw && t.cbreak {
		return nil
	}
	st, err := termios.MakeCbreak(t.fd)
	if err != nil {
		return err
	}
	t.enteredModeLocked(st, true)
	t.startWinchLocked()
	return nil
}

// enteredModeLocked records a switch to raw or cbreak mode. prev is only
// kept when coming from the original mode, so that switching between the
// two doesn't lose what Restore has to go back to.
func (t *Terminal) enteredModeLocked(prev *termios.State, cbreak bool) {
	if t.orig == nil {
		t.orig = prev
	}
	t.raw = true
	t.cbreak = cbreak
}

// Restore puts the terminal back to the state it had when Open was called.
func (t *Terminal) Restore() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.orig == nil {
		return nil
	}
	err := t.orig.Restore()
	t.orig = nil
	t.raw = false
	return err
}

// Size returns the current size of the terminal (cols, rows).
func (t *Terminal) Size() (cols, rows int, err error) {
	return termios.Size(t.fd)
}

// --- resize (SIGWINCH) ---

func (t *Terminal) startWinchLocked() {
	t.winchOnce.Do(func() {
		t.winchCh = make(chan os.Signal, 1)
		signal.Notify(t.winchCh, syscall.SIGWINCH)
		go t.winchLoop()
	})
}

func (t *Terminal) stopWinchLocked() {
	select {
	case <-t.stopWinch:
		// already stopped
	default:
		close(t.stopWinch)
		if t.winchCh != nil {
			signal.Stop(t.winchCh)
		}
	}
}

func (t *Terminal) winchLoop() {
	for {
		select {
		case <-t.stopWinch:
			return
		case <-t.winchCh:
			cols, rows, err := termios.Size(t.fd)
			if err != nil {
				continue
			}
			t.pushResize(event.ResizeEvent{Cols: cols, Rows: rows})
		}
	}
}

// pushResize queues ev without ever blocking the signal handler path. If
// the queue is full the oldest entry goes, not ev: the size that matters
// is the latest one.
func (t *Terminal) pushResize(ev event.ResizeEvent) {
	for {
		select {
		case t.resizeCh <- ev:
			return
		default:
		}
		select {
		case <-t.resizeCh:
		default:
		}
	}
}

// --- 2. give instructions ---

// Write sends raw bytes to the terminal.
func (t *Terminal) Write(p []byte) (int, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	return t.f.Write(p)
}

func (t *Terminal) writeLocked(s string) (int, error) {
	return t.f.Write([]byte(s))
}

// WriteString is a convenience wrapper.
func (t *Terminal) WriteString(s string) (int, error) {
	return t.Write([]byte(s))
}

// Print formats and writes to the terminal.
func (t *Terminal) Print(a ...any) error {
	_, err := t.WriteString(fmt.Sprint(a...))
	return err
}

// Printf formats and writes to the terminal.
func (t *Terminal) Printf(format string, a ...any) error {
	_, err := t.WriteString(fmt.Sprintf(format, a...))
	return err
}

// CSI sends a CSI sequence.
func (t *Terminal) CSI(params ...any) error {
	_, err := t.WriteString(ansi.CSI(params...))
	return err
}

// OSC sends an OSC sequence.
func (t *Terminal) OSC(cmd int, args ...string) error {
	_, err := t.WriteString(ansi.OSC(cmd, args...))
	return err
}

// Clear erases the whole screen and moves the cursor home.
func (t *Terminal) Clear() error {
	_, err := t.WriteString(ansi.ClearScreen())
	return err
}

// MoveTo moves the cursor to 1-based (row, col).
func (t *Terminal) MoveTo(row, col int) error {
	_, err := t.WriteString(ansi.CursorPosition(row, col))
	return err
}

// SetTitle sets the terminal window title.
func (t *Terminal) SetTitle(title string) error {
	_, err := t.WriteString(ansi.SetTitle(title))
	return err
}

// HideCursor / ShowCursor
func (t *Terminal) HideCursor() error {
	_, err := t.WriteString(ansi.CursorHide())
	return err
}
func (t *Terminal) ShowCursor() error {
	_, err := t.WriteString(ansi.CursorShow())
	return err
}

// --- 3. understand the terminal ---

// readLoop owns the only blocking Read on f, for the Terminal's lifetime.
// It exists because a blocked Read is not reliably interrupted by
// SIGWINCH: Go's runtime routes a tty's Read through the integrated
// poller (epoll/kqueue), and a goroutine parked there only wakes when the
// fd becomes readable — a signal alone doesn't do that. Without this, a
// resize delivered while nobody is typing would sit in resizeCh unnoticed
// until the next keypress unblocked the read. Running the blocking read
// in its own goroutine and feeding chunks through readCh lets
// ReadEvent/TryReadEvent select across resize and input instead.
//
// Close stops it through wake. Closing f isn't enough: a Read already
// blocked on a tty stays blocked, and would go on to swallow the next
// thing typed after the Terminal is gone.
func (t *Terminal) readLoop(wake *os.File) {
	defer wake.Close()
	buf := make([]byte, 256)
	for {
		woken, err := termios.WaitReadable(t.fd, int(wake.Fd()))
		if woken {
			t.stopReading(os.ErrClosed)
			return
		}
		if err != nil && err != termios.ErrFdTooLarge {
			t.stopReading(err)
			return
		}
		// With ErrFdTooLarge there is no way to wait for both, so just
		// block in Read.
		n, err := t.f.Read(buf)
		if n > 0 {
			chunk := make([]byte, n)
			copy(chunk, buf[:n])
			select {
			case t.readCh <- chunk:
			case <-t.stopWinch:
				t.stopReading(os.ErrClosed)
				return
			}
		}
		if err != nil {
			t.stopReading(err)
			return
		}
	}
}

// stopReading records why input ended and wakes anyone waiting for it.
func (t *Terminal) stopReading(err error) {
	t.readErrMu.Lock()
	t.readErr = err
	t.readErrMu.Unlock()
	close(t.readCh)
}

func (t *Terminal) readErrLocked() error {
	t.readErrMu.Lock()
	defer t.readErrMu.Unlock()
	if t.readErr != nil {
		return t.readErr
	}
	return io.EOF
}

// ReadEvent blocks until a complete event is available.
// It also surfaces ResizeEvent when the terminal is resized (SIGWINCH),
// even if nothing has been typed since the resize happened.
func (t *Terminal) ReadEvent() (event.Event, error) {
	if ev := t.dequeue(); ev != nil {
		return ev, nil
	}
	return t.nextEvent(nil)
}

// dequeue returns the oldest event set aside by a query, or nil.
func (t *Terminal) dequeue() event.Event {
	if len(t.queued) == 0 {
		return nil
	}
	ev := t.queued[0]
	t.queued = t.queued[1:]
	return ev
}

func (t *Terminal) feed(data []byte) {
	t.parser.Feed(data)
	t.lastFeed = time.Now()
}

// nextEvent blocks for the next event from the terminal, or until
// deadline fires, which returns ErrQueryTimeout. A nil deadline never does.
func (t *Terminal) nextEvent(deadline <-chan time.Time) (event.Event, error) {
	for {
		if ev := t.parser.Next(); ev != nil {
			return ev, nil
		}

		var escape <-chan time.Time
		if t.parser.Pending() {
			timer := time.NewTimer(time.Until(t.lastFeed.Add(escapeTimeout)))
			defer timer.Stop()
			escape = timer.C
		}

		select {
		case ev := <-t.resizeCh:
			return ev, nil
		case data, ok := <-t.readCh:
			if !ok {
				return t.endOfInput()
			}
			t.feed(data)
		case <-escape:
			// select picks at random when input is ready too, and
			// input that has arrived may complete the sequence.
			select {
			case data, ok := <-t.readCh:
				if !ok {
					return t.endOfInput()
				}
				t.feed(data)
			default:
				return t.parser.Flush(), nil
			}
		case <-deadline:
			return nil, ErrQueryTimeout
		}
	}
}

// endOfInput is what reading returns once the input is closed: a key left
// Pending, if there is one, since nothing can follow it, then the error.
func (t *Terminal) endOfInput() (event.Event, error) {
	if ev := t.parser.Flush(); ev != nil {
		return ev, nil
	}
	return nil, t.readErrLocked()
}

// TryReadEvent returns an event if one is already available,
// otherwise (nil, false, nil). Also checks pending resizes, and drains
// any input the background reader has already picked up without blocking.
func (t *Terminal) TryReadEvent() (event.Event, bool, error) {
	if ev := t.dequeue(); ev != nil {
		return ev, true, nil
	}
	if ev := t.parser.Next(); ev != nil {
		return ev, true, nil
	}
	select {
	case ev := <-t.resizeCh:
		return ev, true, nil
	case data, ok := <-t.readCh:
		if !ok {
			ev, err := t.endOfInput()
			return ev, ev != nil, err
		}
		t.feed(data)
		if ev := t.parser.Next(); ev != nil {
			return ev, true, nil
		}
		return nil, false, nil
	default:
		if t.parser.Pending() && time.Since(t.lastFeed) >= escapeTimeout {
			return t.parser.Flush(), true, nil
		}
		return nil, false, nil
	}
}

// query sends q and waits for the event match says it is done with. Events
// that aren't match's own (typing, a resize) are set aside for ReadEvent to
// return afterwards.
func (t *Terminal) query(q string, match func(event.Event) (mine, done bool)) (event.Event, error) {
	if _, err := t.WriteString(q); err != nil {
		return nil, err
	}
	timer := time.NewTimer(queryTimeout)
	defer timer.Stop()
	for {
		ev, err := t.nextEvent(timer.C)
		if err != nil {
			return nil, err
		}
		mine, done := match(ev)
		if done {
			return ev, nil
		}
		if !mine {
			t.queued = append(t.queued, ev)
		}
	}
}

// QueryCursor asks the terminal for the current cursor position
// and waits for the reply, or returns ErrQueryTimeout.
func (t *Terminal) QueryCursor() (row, col int, err error) {
	ev, err := t.query(ansi.QueryCursorPosition(), func(ev event.Event) (mine, done bool) {
		_, ok := ev.(event.CursorPositionEvent)
		return ok, ok
	})
	if err != nil {
		return 0, 0, err
	}
	cp := ev.(event.CursorPositionEvent)
	return cp.Row, cp.Col, nil
}

// QueryForegroundColor asks the terminal for its foreground color and
// waits for the reply, or returns ErrQueryTimeout.
func (t *Terminal) QueryForegroundColor() (r, g, b uint16, err error) {
	return t.queryColor(ansi.QueryFgColor(), 10)
}

// QueryBackgroundColor asks the terminal for its background color and
// waits for the reply, or returns ErrQueryTimeout.
func (t *Terminal) QueryBackgroundColor() (r, g, b uint16, err error) {
	return t.queryColor(ansi.QueryBgColor(), 11)
}

func (t *Terminal) queryColor(query string, which int) (r, g, b uint16, err error) {
	ev, err := t.query(query, func(ev event.Event) (mine, done bool) {
		ce, ok := ev.(event.ColorEvent)
		ok = ok && ce.Which == which
		return ok, ok
	})
	if err != nil {
		return 0, 0, 0, err
	}
	ce := ev.(event.ColorEvent)
	return ce.R, ce.G, ce.B, nil
}

// QueryMode asks whether the terminal knows a DEC private mode, such as
// 2026 for synchronized output, and what state it is in.
//
// The question is followed by a device attributes query, which nearly
// every terminal answers, so one that ignores mode queries is reported as
// ModeUnknown right away instead of after a timeout.
func (t *Terminal) QueryMode(mode int) (event.ModeState, error) {
	state := event.ModeUnknown
	_, err := t.query(ansi.QueryMode(mode)+ansi.QueryDeviceAttributes(), func(ev event.Event) (mine, done bool) {
		if mr, ok := ev.(event.ModeReportEvent); ok && mr.Private && mr.Mode == mode {
			state = mr.State
			return true, false
		}
		da, ok := ev.(event.DeviceAttributesEvent)
		ok = ok && !da.Secondary
		return ok, ok
	})
	return state, err
}

// --- 4. mode management ---

// EnterAltScreen switches to the alternate screen buffer.
func (t *Terminal) EnterAltScreen() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.altScreen {
		return nil
	}
	if _, err := t.writeLocked(ansi.AltScreen(true)); err != nil {
		return err
	}
	t.altScreen = true
	return nil
}

// ExitAltScreen returns to the normal screen buffer.
func (t *Terminal) ExitAltScreen() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.altScreen {
		return nil
	}
	if _, err := t.writeLocked(ansi.AltScreen(false)); err != nil {
		return err
	}
	t.altScreen = false
	return nil
}

// EnableMouse turns on SGR mouse tracking.
func (t *Terminal) EnableMouse() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.mouse {
		return nil
	}
	if _, err := t.writeLocked(ansi.MouseTracking(true)); err != nil {
		return err
	}
	t.mouse = true
	return nil
}

// DisableMouse turns mouse tracking off.
func (t *Terminal) DisableMouse() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.mouse {
		return nil
	}
	if _, err := t.writeLocked(ansi.MouseTracking(false)); err != nil {
		return err
	}
	t.mouse = false
	return nil
}

// EnableMousePixels makes mouse events carry pixel positions, marked by
// MouseEvent.Pixels. It needs mouse tracking on as well. A terminal
// without the mode (1016) ignores it and keeps reporting cells, which the
// reports don't show, so check with QueryMode first.
func (t *Terminal) EnableMousePixels() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.pixels {
		return nil
	}
	if _, err := t.writeLocked(ansi.MousePixels(true)); err != nil {
		return err
	}
	t.pixels = true
	t.parser.SetMousePixels(true)
	return nil
}

// DisableMousePixels goes back to reporting mouse positions in cells.
func (t *Terminal) DisableMousePixels() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.pixels {
		return nil
	}
	seq := ansi.MousePixels(false)
	if t.mouse {
		seq += ansi.MouseTracking(true)
	}
	if _, err := t.writeLocked(seq); err != nil {
		return err
	}
	t.pixels = false
	t.parser.SetMousePixels(false)
	return nil
}

// EnableBracketedPaste enables bracketed paste mode.
func (t *Terminal) EnableBracketedPaste() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.paste {
		return nil
	}
	if _, err := t.writeLocked(ansi.BracketedPaste(true)); err != nil {
		return err
	}
	t.paste = true
	return nil
}

// DisableBracketedPaste disables bracketed paste mode.
func (t *Terminal) DisableBracketedPaste() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.paste {
		return nil
	}
	if _, err := t.writeLocked(ansi.BracketedPaste(false)); err != nil {
		return err
	}
	t.paste = false
	return nil
}

// EnableFocusReporting enables focus in/out events.
func (t *Terminal) EnableFocusReporting() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.focus {
		return nil
	}
	if _, err := t.writeLocked(ansi.FocusReporting(true)); err != nil {
		return err
	}
	t.focus = true
	return nil
}

// DisableFocusReporting disables focus reporting.
func (t *Terminal) DisableFocusReporting() error {
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.focus {
		return nil
	}
	if _, err := t.writeLocked(ansi.FocusReporting(false)); err != nil {
		return err
	}
	t.focus = false
	return nil
}

// BeginSyncUpdate tells the terminal to buffer subsequent output and
// present it atomically once EndSyncUpdate is called, avoiding visible
// tearing during a multi-write screen update. Support varies by
// terminal — an unsupporting terminal just ignores the sequence and
// renders normally.
func (t *Terminal) BeginSyncUpdate() error {
	_, err := t.WriteString(ansi.SynchronizedOutput(true))
	return err
}

// EndSyncUpdate ends a synchronized update started by BeginSyncUpdate.
func (t *Terminal) EndSyncUpdate() error {
	_, err := t.WriteString(ansi.SynchronizedOutput(false))
	return err
}

// SyncUpdate runs fn between BeginSyncUpdate and EndSyncUpdate. EndSyncUpdate
// always runs, even if fn returns an error, so a failed frame doesn't leave
// the terminal permanently buffering output.
func (t *Terminal) SyncUpdate(fn func() error) error {
	if err := t.BeginSyncUpdate(); err != nil {
		return err
	}
	defer t.EndSyncUpdate()
	return fn()
}
