package parser

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"strings"
	"testing"

	"github.com/dominionthedev/leak/event"
)

// The format is documented in testdata/README.md.
type inputCase struct {
	Name   string
	In     []string
	Flush  bool
	Pixels bool
	Events []string
}

func loadInputCases(tb testing.TB) []inputCase {
	tb.Helper()
	data, err := os.ReadFile("../testdata/input.json")
	if err != nil {
		tb.Fatal(err)
	}
	var cases []inputCase
	if err := json.Unmarshal(data, &cases); err != nil {
		tb.Fatal(err)
	}
	return cases
}

func toBytes(s string) []byte {
	var out []byte
	for _, r := range s {
		out = append(out, byte(r))
	}
	return out
}

func next(p *Parser, out []string) []string {
	for ev := p.Next(); ev != nil; ev = p.Next() {
		out = append(out, describe(ev))
	}
	return out
}

func run(c inputCase, reads [][]byte) []string {
	p := New()
	p.SetMousePixels(c.Pixels)
	got := []string{}
	for _, r := range reads {
		p.Feed(r)
		got = next(p, got)
	}
	if c.Flush {
		if ev := p.Flush(); ev != nil {
			got = append(got, describe(ev))
		}
	}
	return got
}

func TestSharedInputCases(t *testing.T) {
	for _, c := range loadInputCases(t) {
		t.Run(c.Name, func(t *testing.T) {
			var reads [][]byte
			for _, s := range c.In {
				reads = append(reads, toBytes(s))
			}
			if got := run(c, reads); !reflect.DeepEqual(got, c.Events) {
				t.Errorf("got  %q\nwant %q", got, c.Events)
			}
			var single [][]byte
			for _, b := range bytes.Join(reads, nil) {
				single = append(single, []byte{b})
			}
			if got := run(c, single); !reflect.DeepEqual(got, c.Events) {
				t.Errorf("byte by byte: got  %q\nwant %q", got, c.Events)
			}
		})
	}
}

// FuzzParser checks that no input panics or grows the buffer without
// bound, and that how the input is split into reads doesn't matter.
func FuzzParser(f *testing.F) {
	for _, c := range loadInputCases(f) {
		f.Add(toBytes(strings.Join(c.In, "")), 3)
	}
	f.Fuzz(func(t *testing.T, in []byte, at int) {
		whole := New()
		whole.Feed(in)
		want := next(whole, nil)

		if at < 0 || at > len(in) {
			at = len(in) / 2
		}
		split := New()
		split.Feed(in[:at])
		got := next(split, nil)
		split.Feed(in[at:])
		got = next(split, got)
		if !reflect.DeepEqual(got, want) {
			t.Fatalf("split at %d: got %q, want %q", at, got, want)
		}
		if len(whole.buf) > MaxString+4 {
			t.Fatalf("%d bytes left buffered", len(whole.buf))
		}
	})
}

func describe(ev event.Event) string {
	switch e := ev.(type) {
	case event.KeyEvent:
		s := "key " + mods(e.Mod) + keyName(e)
		return s + [...]string{"", " repeat", " release"}[e.Action]
	case event.MouseEvent:
		s := fmt.Sprintf("mouse %s %s%s %d,%d",
			[...]string{"press", "release", "drag", "motion"}[e.Action], mods(e.Mod),
			[...]string{"none", "left", "middle", "right", "wheel-up", "wheel-down",
				"wheel-left", "wheel-right", "back", "forward"}[e.Button], e.X, e.Y)
		if e.Pixels {
			s += "px"
		}
		return s
	case event.PasteEvent:
		return "paste " + e.Text
	case event.FocusEvent:
		if e.Gained {
			return "focus in"
		}
		return "focus out"
	case event.CursorPositionEvent:
		return fmt.Sprintf("cursor %d,%d", e.Row, e.Col)
	case event.DeviceAttributesEvent:
		kind := "primary"
		if e.Secondary {
			kind = "secondary"
		}
		return fmt.Sprintf("da %s %s", kind, strings.Trim(strings.ReplaceAll(fmt.Sprint(e.Params), " ", ";"), "[]"))
	case event.ColorEvent:
		return fmt.Sprintf("color %d %x/%x/%x", e.Which, e.R, e.G, e.B)
	case event.ModeReportEvent:
		q := ""
		if e.Private {
			q = "?"
		}
		return fmt.Sprintf("mode %s%d %s", q, e.Mode,
			[...]string{"unknown", "set", "reset", "permanently-set", "permanently-reset"}[e.State])
	case event.DCSEvent:
		return "dcs " + e.Data
	case event.APCEvent:
		return "apc " + e.Data
	}
	return fmt.Sprintf("%#v", ev)
}

func mods(m event.Modifier) string {
	s := ""
	for i, name := range []string{"shift+", "alt+", "ctrl+", "meta+"} {
		if m&(1<<i) != 0 {
			s += name
		}
	}
	return s
}

func keyName(e event.KeyEvent) string {
	switch {
	case e.Key == event.KeyRune && e.Rune == ' ':
		return "space"
	case e.Key == event.KeyRune:
		return string(e.Rune)
	case e.Key >= event.KeyF1:
		return fmt.Sprintf("f%d", e.Key-event.KeyF1+1)
	}
	return [...]string{"up", "down", "right", "left", "home", "end", "pageup", "pagedown",
		"insert", "delete", "backspace", "tab", "enter", "escape"}[e.Key-event.KeyUp]
}
