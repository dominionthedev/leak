//! Shows every event the terminal sends. Press q to quit.

#[cfg(unix)]
fn main() -> std::io::Result<()> {
    use leak::{Event, KeyCode, Terminal, ansi};

    let mut term = Terminal::open()?;
    term.enable_raw()?;
    term.enter_alt_screen()?;
    term.set_mouse(true)?;
    term.set_bracketed_paste(true)?;
    term.set_focus_reporting(true)?;
    term.send(ansi::set_title("leak events"))?;
    term.send("Type, click, scroll, paste, resize. Press q to quit.\r\n\r\n")?;

    loop {
        let event = term.read_event()?;
        term.send(format_args!("{event:?}\r\n"))?;
        if matches!(event, Event::Key(key) if key.code == KeyCode::Char('q')) {
            return Ok(());
        }
    }
}

#[cfg(not(unix))]
fn main() {}
