//! Drives a `Terminal` through a pseudo-terminal, with the test playing the
//! emulator.
#![cfg(target_os = "linux")]

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::time::Duration;

use leak::{ColorTarget, Event, KeyCode, KeyEvent, ModeState, Modifiers};
use rustix::termios::{LocalModes, tcgetattr};

mod pty;
use pty::{open, open_tty};

const SECOND: Duration = Duration::from_secs(1);

/// Reads what the emulator receives, up to and including `until`.
fn received(mut master: &File, until: &str) -> String {
    let mut got = Vec::new();
    while !String::from_utf8_lossy(&got).contains(until) {
        let mut buf = [0; 256];
        let n = master.read(&mut buf).unwrap();
        got.extend(&buf[..n]);
    }
    String::from_utf8(got).unwrap()
}

fn key(code: KeyCode) -> Event {
    Event::Key(code.into())
}

#[test]
fn escape_is_delivered_and_split_sequences_survive() {
    let (mut term, mut master, _) = open();
    term.enable_raw().unwrap();

    master.write_all(b"\x1b").unwrap();
    assert_eq!(term.read_event().unwrap(), key(KeyCode::Escape));
    master.write_all(b"\x1b").unwrap();
    assert_eq!(term.poll_event(SECOND).unwrap(), Some(key(KeyCode::Escape)));
    // Not given time to tell, polling must not guess.
    master.write_all(b"\x1b").unwrap();
    assert_eq!(term.poll_event(Duration::from_millis(5)).unwrap(), None);
    master.write_all(b"[A").unwrap();
    assert_eq!(term.read_event().unwrap(), key(KeyCode::Up));
}

#[test]
fn queries_answer_and_keep_other_input() {
    let (mut term, mut master, _) = open();
    term.enable_raw().unwrap();
    master
        .write_all(b"a\x1b[3;7Rb\x1b]11;rgb:1/2/3\x07")
        .unwrap();
    assert_eq!(term.query_cursor().unwrap(), (3, 7));
    let color = term.query_color(ColorTarget::Background).unwrap();
    assert_eq!((color.r, color.g, color.b), (1, 2, 3));
    for c in ['a', 'b'] {
        assert_eq!(term.read_event().unwrap(), key(KeyCode::Char(c)));
    }
}

#[test]
fn query_times_out_without_a_reply() {
    let (mut term, _master, _) = open();
    term.enable_raw().unwrap();
    assert_eq!(term.query_cursor().unwrap_err().kind(), ErrorKind::TimedOut);
}

#[test]
fn mode_query() {
    let da = "\x1b[?62c";
    for (reply, want) in [
        ("\x1b[?2026;2$y", ModeState::Reset),
        ("\x1b[?2026;0$y", ModeState::Unknown),
        ("", ModeState::Unknown),
    ] {
        let (mut term, mut master, _) = open();
        term.enable_raw().unwrap();
        write!(master, "a{reply}{da}").unwrap();
        assert_eq!(term.query_mode(2026).unwrap(), want);
        assert_eq!(term.read_event().unwrap(), key(KeyCode::Char('a')));
        assert_eq!(term.poll_event(Duration::ZERO).unwrap(), None);
    }
}

#[test]
fn raw_and_cbreak_switch_and_restore() {
    let (mut term, _master, path) = open();
    let tty = open_tty(&path);
    let modes = || tcgetattr(&tty).unwrap().local_modes;
    let original = modes();
    term.enable_cbreak().unwrap();
    assert!(modes().contains(LocalModes::ISIG) && !modes().contains(LocalModes::ICANON));
    term.enable_raw().unwrap();
    assert!(!modes().contains(LocalModes::ISIG));
    term.enable_cbreak().unwrap();
    assert!(modes().contains(LocalModes::ISIG));
    drop(term);
    assert_eq!(modes(), original);
}

#[test]
fn closing_leaves_the_alt_screen_only_if_entered() {
    for entered in [false, true] {
        let (mut term, master, path) = open();
        let _hold = open_tty(&path); // keeps the output readable
        if entered {
            term.enter_alt_screen().unwrap();
        }
        term.close().unwrap();
        let got = received(&master, "\x1b[0m");
        assert_eq!(got.contains("\x1b[?1049l"), entered, "{got:?}");
    }
}

#[test]
fn mouse_pixels_are_marked() {
    let (mut term, mut master, _) = open();
    term.enable_raw().unwrap();
    term.set_mouse(true).unwrap();
    for pixels in [false, true, false] {
        term.set_mouse_pixels(pixels).unwrap();
        master.write_all(b"\x1b[<0;5;6M").unwrap();
        match term.read_event().unwrap() {
            Event::Mouse(m) => assert_eq!(m.pixels, pixels),
            other => panic!("{other:?}"),
        }
    }
    received(&master, "\x1b[?1016l\x1b[?1000h\x1b[?1002h\x1b[?1006h");
}

#[test]
fn sync_update_ends_even_if_drawing_fails() {
    let (mut term, master, _) = open();
    term.enable_raw().unwrap();
    let failed = term.sync_update(|t| {
        t.send("x")?;
        Err::<(), _>(ErrorKind::Other.into())
    });
    assert!(failed.is_err());
    assert_eq!(received(&master, "\x1b[?2026l"), "\x1b[?2026hx\x1b[?2026l");
}

#[test]
fn hangup_ends_input() {
    let (mut term, mut master, _) = open();
    term.enable_raw().unwrap();
    master.write_all(b"\x1b[1;5A").unwrap();
    let up = KeyEvent::new(KeyCode::Up, Modifiers::CTRL);
    assert_eq!(term.read_event().unwrap(), Event::Key(up));
    drop(master);
    assert_eq!(
        term.read_event().unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
}
