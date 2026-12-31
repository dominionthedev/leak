package event

// Event is the interface implemented by all terminal events.
type Event interface {
	event()
}

// Key represents a special key or a printable character.
type Key int

const (
	KeyNone Key = iota
	KeyRune     // printable character is in KeyEvent.Rune
	KeyUp
	KeyDown
	KeyRight
	KeyLeft
	KeyHome
	KeyEnd
	KeyPageUp
	KeyPageDown
	KeyInsert
	KeyDelete
	KeyBackspace
	KeyTab
	KeyEnter
	KeyEscape
	KeyF1
	KeyF2
	KeyF3
	KeyF4
	KeyF5
	KeyF6
	KeyF7
	KeyF8
	KeyF9
	KeyF10
	KeyF11
	KeyF12
)

// Modifier is a bit-field of modifier keys.
type Modifier int

const (
	ModNone  Modifier = 0
	ModShift Modifier = 1 << (iota - 1)
	ModAlt
	ModCtrl
	ModMeta // Super / Win / Cmd
)

// KeyEvent is produced for keyboard input.
type KeyEvent struct {
	Key  Key
	Rune rune
	Mod  Modifier
}

func (KeyEvent) event() {}

// MouseButton identifies which button.
type MouseButton int

const (
	ButtonNone MouseButton = iota
	ButtonLeft
	ButtonMiddle
	ButtonRight
	ButtonWheelUp
	ButtonWheelDown
	ButtonWheelLeft
	ButtonWheelRight
	ButtonBack
	ButtonForward
)

// MouseAction is the kind of mouse action.
type MouseAction int

const (
	MousePress MouseAction = iota
	MouseRelease
	MouseDrag
	MouseMotion
)

// MouseEvent is produced when mouse tracking is enabled.
type MouseEvent struct {
	X, Y   int
	Button MouseButton
	Action MouseAction
	Mod    Modifier
}

func (MouseEvent) event() {}

// PasteEvent is produced under bracketed paste mode.
type PasteEvent struct {
	Text string
}

func (PasteEvent) event() {}

// ResizeEvent is produced when the terminal size changes
// (you normally detect this via SIGWINCH yourself and call Size()).
type ResizeEvent struct {
	Cols, Rows int
}

func (ResizeEvent) event() {}

// FocusEvent is produced when focus reporting is enabled.
type FocusEvent struct {
	Gained bool
}

func (FocusEvent) event() {}

// CursorPositionEvent is the reply to a cursor-position query (DSR).
type CursorPositionEvent struct {
	Row, Col int
}

func (CursorPositionEvent) event() {}

// DeviceAttributesEvent is the reply to a DA query.
//
// Primary DA replies (query: ansi.QueryDeviceAttributes) start with '?'
// and describe the terminal's own capabilities; secondary DA replies
// (query: ansi.QuerySecondaryDA) start with '>' and typically report
// terminal type/firmware version. Secondary reports which one this is;
// Params holds the ;-separated numbers with that leading marker
// stripped. Raw is kept for anything Params doesn't cover.
type DeviceAttributesEvent struct {
	Raw       string
	Secondary bool
	Params    []int
}

func (DeviceAttributesEvent) event() {}

// ColorEvent is the reply to a foreground/background color query (OSC
// 10/11). R, G, B are the 16-bit channel values as the terminal reported
// them — most terminals report 4 hex digits per channel (0-65535), some
// report fewer; either way the value is left as returned, not rescaled.
type ColorEvent struct {
	Which   int // 10 = foreground, 11 = background
	R, G, B uint16
}

func (ColorEvent) event() {}
