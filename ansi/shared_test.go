package ansi

import (
	"encoding/json"
	"os"
	"reflect"
	"testing"
)

// The format is documented in testdata/README.md.
func TestSharedOutputCases(t *testing.T) {
	funcs := map[string]any{
		"cursor_up": CursorUp, "cursor_down": CursorDown, "cursor_forward": CursorForward,
		"cursor_back": CursorBack, "cursor_next_line": CursorNextLine, "cursor_prev_line": CursorPrevLine,
		"cursor_column": CursorColumn, "cursor_position": CursorPosition, "cursor_save": CursorSave,
		"cursor_restore": CursorRestore, "cursor_hide": CursorHide, "cursor_show": CursorShow,
		"cursor_style": CursorStyle, "erase_display": EraseDisplay, "erase_line": EraseLine,
		"clear_screen": ClearScreen, "scroll_up": ScrollUp, "scroll_down": ScrollDown,
		"insert_lines": InsertLines, "delete_lines": DeleteLines, "erase_chars": EraseChars,
		"set_scroll_region": SetScrollRegion, "reset_scroll_region": ResetScrollRegion,
		"alt_screen": AltScreen, "mouse_tracking": MouseTracking, "mouse_pixels": MousePixels,
		"bracketed_paste": BracketedPaste, "focus_reporting": FocusReporting,
		"synchronized_output": SynchronizedOutput, "set_title": SetTitle, "set_icon_name": SetIconName,
		"reset": Reset, "bold": Bold, "dim": Dim, "italic": Italic, "underline": Underline,
		"blink": Blink, "reverse": Reverse, "hidden": Hidden, "strike": Strike,
		"fg_color": FgColor, "bg_color": BgColor, "fg_256": Fg256, "bg_256": Bg256,
		"fg_true_color": FgTrueColor, "bg_true_color": BgTrueColor,
		"query_cursor_position": QueryCursorPosition, "query_device_attributes": QueryDeviceAttributes,
		"query_secondary_da": QuerySecondaryDA, "query_mode": QueryMode,
		"query_fg_color": QueryFgColor, "query_bg_color": QueryBgColor,
	}

	data, err := os.ReadFile("../testdata/output.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Call []any
		Out  string
	}
	if err := json.Unmarshal(data, &cases); err != nil {
		t.Fatal(err)
	}
	seen := map[string]bool{}
	for _, c := range cases {
		name := c.Call[0].(string)
		seen[name] = true
		fn, ok := funcs[name]
		if !ok {
			t.Errorf("no function for %q", name)
			continue
		}
		var args []reflect.Value
		for _, a := range c.Call[1:] {
			if n, ok := a.(float64); ok {
				a = int(n)
			}
			args = append(args, reflect.ValueOf(a))
		}
		var want []byte
		for _, r := range c.Out {
			want = append(want, byte(r))
		}
		if got := reflect.ValueOf(fn).Call(args)[0].String(); got != string(want) {
			t.Errorf("%v = %q, want %q", c.Call, got, want)
		}
	}
	for name := range funcs {
		if !seen[name] {
			t.Errorf("%s has no shared case", name)
		}
	}
}
