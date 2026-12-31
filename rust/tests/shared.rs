//! Runs the cases in ../testdata, which the Go version runs too. Their
//! format is documented in ../testdata/README.md.

use std::fmt::Write;

use leak::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct InputCase {
    name: String,
    #[serde(rename = "in")]
    reads: Vec<String>,
    #[serde(default)]
    flush: bool,
    #[serde(default)]
    pixels: bool,
    events: Vec<String>,
}

#[derive(Deserialize)]
struct OutputCase {
    call: Vec<serde_json::Value>,
    out: String,
}

fn load<T: serde::de::DeserializeOwned>(file: &str) -> Vec<T> {
    let path = format!("{}/../testdata/{file}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn bytes(s: &str) -> Vec<u8> {
    s.chars().map(|c| u8::try_from(c).unwrap()).collect()
}

fn run(case: &InputCase, reads: &[&[u8]]) -> Vec<String> {
    let mut parser = Parser::new();
    parser.set_mouse_pixels(case.pixels);
    let mut got = vec![];
    for read in reads {
        parser.feed(read);
        got.extend(std::iter::from_fn(|| parser.next_event()).map(describe));
    }
    if case.flush {
        got.extend(parser.flush().map(describe));
    }
    got
}

#[test]
fn input() {
    for case in load::<InputCase>("input.json") {
        let reads: Vec<_> = case.reads.iter().map(|s| bytes(s)).collect();
        let whole: Vec<_> = reads.iter().map(Vec::as_slice).collect();
        assert_eq!(run(&case, &whole), case.events, "{}", case.name);
        let all = reads.concat();
        let single: Vec<_> = all.chunks(1).collect();
        assert_eq!(
            run(&case, &single),
            case.events,
            "{}, byte by byte",
            case.name
        );
    }
}

/// No input may panic, and how it is split into reads must not matter.
/// Pieces of the real cases are glued together at random, because random
/// bytes alone rarely get past the first ESC.
#[test]
fn random_input() {
    let corpus: Vec<_> = load::<InputCase>("input.json")
        .iter()
        .map(|c| bytes(&c.reads.concat()))
        .collect();
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..20_000 {
        let mut input = vec![];
        for _ in 0..1 + random(4) {
            let piece = &corpus[random(corpus.len())];
            let from = random(piece.len() + 1);
            input.extend(&piece[from..from + random(piece.len() - from + 1)]);
            if random(3) == 0 {
                input.push(random(256) as u8);
            }
        }
        let case = InputCase {
            name: String::new(),
            reads: vec![],
            flush: true,
            pixels: false,
            events: vec![],
        };
        let (a, b) = input.split_at(random(input.len() + 1));
        assert_eq!(
            run(&case, &[&input]),
            run(&case, &[a, b]),
            "{input:?} split at {}",
            a.len()
        );
    }
}

fn describe(event: Event) -> String {
    match event {
        Event::Key(k) => {
            let action = match k.action {
                KeyAction::Press => "",
                KeyAction::Repeat => " repeat",
                KeyAction::Release => " release",
            };
            let name = match k.code {
                KeyCode::Char(' ') => "space".into(),
                KeyCode::Char(c) => c.to_string(),
                other => format!("{other:?}").to_lowercase().replace(['(', ')'], ""),
            };
            format!("key {}{name}{action}", mods(k.modifiers))
        }
        Event::Mouse(m) => {
            let button = match m.button {
                MouseButton::WheelUp => "wheel-up".into(),
                MouseButton::WheelDown => "wheel-down".into(),
                MouseButton::WheelLeft => "wheel-left".into(),
                MouseButton::WheelRight => "wheel-right".into(),
                other => format!("{other:?}").to_lowercase(),
            };
            let action = format!("{:?}", m.action).to_lowercase();
            let unit = if m.pixels { "px" } else { "" };
            format!(
                "mouse {action} {}{button} {},{}{unit}",
                mods(m.modifiers),
                m.x,
                m.y
            )
        }
        Event::Paste(p) => format!("paste {}", p.text),
        Event::Focus(gained) => format!("focus {}", if gained { "in" } else { "out" }),
        Event::CursorPosition { row, col } => format!("cursor {row},{col}"),
        Event::DeviceAttributes(da) => {
            let params: Vec<_> = da.params.iter().map(u32::to_string).collect();
            let kind = if da.secondary { "secondary" } else { "primary" };
            format!("da {kind} {}", params.join(";"))
        }
        Event::Color(c) => {
            let target = if c.target == ColorTarget::Foreground {
                10
            } else {
                11
            };
            format!("color {target} {:x}/{:x}/{:x}", c.r, c.g, c.b)
        }
        Event::Mode(m) => {
            let state = match m.state {
                ModeState::Unknown => "unknown",
                ModeState::Set => "set",
                ModeState::Reset => "reset",
                ModeState::PermanentlySet => "permanently-set",
                ModeState::PermanentlyReset => "permanently-reset",
            };
            format!(
                "mode {}{} {state}",
                if m.private { "?" } else { "" },
                m.mode
            )
        }
        Event::Dcs(data) => format!("dcs {}", String::from_utf8_lossy(&data)),
        Event::Apc(data) => format!("apc {}", String::from_utf8_lossy(&data)),
        other => format!("{other:?}"),
    }
}

fn mods(m: Modifiers) -> String {
    let mut s = String::new();
    for (modifier, name) in [
        (Modifiers::SHIFT, "shift"),
        (Modifiers::ALT, "alt"),
        (Modifiers::CTRL, "ctrl"),
        (Modifiers::META, "meta"),
    ] {
        if m.contains(modifier) {
            write!(s, "{name}+").unwrap();
        }
    }
    s
}

#[test]
fn output() {
    for case in load::<OutputCase>("output.json") {
        let name = case.call[0].as_str().unwrap();
        let n = |i: usize| case.call[i].as_u64().unwrap() as u16;
        let c = |i: usize| case.call[i].as_u64().unwrap() as u8;
        let on = || case.call[1].as_bool().unwrap();
        let text = || case.call[1].as_str().unwrap();
        let got = match name {
            "cursor_up" => ansi::cursor_up(n(1)).to_string(),
            "cursor_down" => ansi::cursor_down(n(1)).to_string(),
            "cursor_forward" => ansi::cursor_forward(n(1)).to_string(),
            "cursor_back" => ansi::cursor_back(n(1)).to_string(),
            "cursor_next_line" => ansi::cursor_next_line(n(1)).to_string(),
            "cursor_prev_line" => ansi::cursor_prev_line(n(1)).to_string(),
            "cursor_column" => ansi::cursor_column(n(1)).to_string(),
            "cursor_position" => ansi::cursor_position(n(1), n(2)).to_string(),
            "cursor_save" => ansi::cursor_save().to_string(),
            "cursor_restore" => ansi::cursor_restore().to_string(),
            "cursor_show" => ansi::cursor_visible(true).to_string(),
            "cursor_hide" => ansi::cursor_visible(false).to_string(),
            "cursor_style" => ansi::cursor_style(c(1)).to_string(),
            "erase_display" => ansi::erase_display(c(1)).to_string(),
            "erase_line" => ansi::erase_line(c(1)).to_string(),
            "erase_chars" => ansi::erase_chars(n(1)).to_string(),
            "clear_screen" => ansi::clear_screen().to_string(),
            "scroll_up" => ansi::scroll_up(n(1)).to_string(),
            "scroll_down" => ansi::scroll_down(n(1)).to_string(),
            "insert_lines" => ansi::insert_lines(n(1)).to_string(),
            "delete_lines" => ansi::delete_lines(n(1)).to_string(),
            "set_scroll_region" => ansi::set_scroll_region(n(1), n(2)).to_string(),
            "reset_scroll_region" => ansi::reset_scroll_region().to_string(),
            "alt_screen" => ansi::alt_screen(on()).to_string(),
            "mouse_tracking" => ansi::mouse_tracking(on()).to_string(),
            "mouse_pixels" => ansi::mouse_pixels(on()).to_string(),
            "bracketed_paste" => ansi::bracketed_paste(on()).to_string(),
            "focus_reporting" => ansi::focus_reporting(on()).to_string(),
            "synchronized_output" => ansi::synchronized_output(on()).to_string(),
            "reset" => ansi::reset().to_string(),
            "bold" => ansi::bold(on()).to_string(),
            "dim" => ansi::dim(on()).to_string(),
            "italic" => ansi::italic(on()).to_string(),
            "underline" => ansi::underline(on()).to_string(),
            "blink" => ansi::blink(on()).to_string(),
            "reverse" => ansi::reverse(on()).to_string(),
            "hidden" => ansi::hidden(on()).to_string(),
            "strike" => ansi::strike(on()).to_string(),
            "fg_color" => ansi::fg_color(c(1)).to_string(),
            "bg_color" => ansi::bg_color(c(1)).to_string(),
            "fg_256" => ansi::fg_256(c(1)).to_string(),
            "bg_256" => ansi::bg_256(c(1)).to_string(),
            "fg_true_color" => ansi::fg_true_color(c(1), c(2), c(3)).to_string(),
            "bg_true_color" => ansi::bg_true_color(c(1), c(2), c(3)).to_string(),
            "set_title" => ansi::set_title(text()).to_string(),
            "set_icon_name" => ansi::set_icon_name(text()).to_string(),
            "query_cursor_position" => ansi::query_cursor_position().to_string(),
            "query_device_attributes" => ansi::query_device_attributes().to_string(),
            "query_secondary_da" => ansi::query_secondary_da().to_string(),
            "query_mode" => ansi::query_mode(n(1)).to_string(),
            "query_fg_color" => ansi::query_fg_color().to_string(),
            "query_bg_color" => ansi::query_bg_color().to_string(),
            other => panic!("no function for {other:?}"),
        };
        assert_eq!(got.as_bytes(), bytes(&case.out), "{:?}", case.call);
    }
}
