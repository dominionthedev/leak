//! On its own because SIGWINCH reaches every `Terminal` in the process, and
//! tests in one file share a process.
#![cfg(target_os = "linux")]

use std::thread;
use std::time::Duration;

use leak::{Event, Size};
use rustix::termios::{Winsize, tcsetwinsize};

mod pty;

#[test]
fn resize_wakes_a_blocked_read() {
    let (mut term, master, _) = pty::open();
    term.enable_raw().unwrap();
    let raise = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        let mut size = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&master, size).unwrap();
        size.ws_col = 100;
        tcsetwinsize(&master, size).unwrap();
        // The pty isn't this process's controlling terminal, so the kernel
        // won't send the signal itself.
        signal_hook::low_level::raise(signal_hook::consts::SIGWINCH).unwrap();
        master
    });
    assert_eq!(
        term.read_event().unwrap(),
        Event::Resize(Size {
            cols: 100,
            rows: 24
        })
    );
    raise.join().unwrap();
}
