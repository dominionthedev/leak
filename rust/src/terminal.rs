use std::collections::VecDeque;
use std::fmt::Display;
use std::fs::File;
use std::io::{self, ErrorKind, IsTerminal, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use rustix::event::Timespec;
use rustix::termios::{self, LocalModes, OptionalActions, Termios};
use signal_hook::{SigId, consts::SIGWINCH, low_level};

use crate::{ColorReport, ColorTarget, Event, ModeState, Parser, Size, ansi};

/// How long an ambiguous ESC prefix may wait for the rest of a sequence
/// before it is taken to be a keypress. See [`Parser::pending`].
const ESCAPE_TIMEOUT: Duration = Duration::from_millis(50);
/// How long a query waits for the terminal's reply.
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);

/// The terminal the program runs in.
///
/// Dropping it leaves every mode that was turned on and restores the
/// terminal's original state. That includes unwinding from a panic, but not
/// [`std::process::exit`] or a panic set to abort.
///
/// Reading and writing both work through this one handle. To write from
/// another thread, use [`writer`](Self::writer).
#[derive(Debug)]
pub struct Terminal {
    tty: File,
    parser: Parser,
    /// When the parser last got input.
    last_feed: Instant,
    /// Read during a query, not yet returned.
    queued: VecDeque<Event>,
    eof: bool,

    /// Readable once the size has changed.
    resized: UnixStream,
    signal: SigId,

    original: Option<Termios>,
    alt_screen: bool,
    mouse: bool,
    pixels: bool,
    closed: bool,
}

impl Terminal {
    /// Opens the terminal the process is attached to: `/dev/tty`, which
    /// works even when stdin and stdout are redirected, or else stdin.
    ///
    /// The terminal keeps its mode until [`enable_raw`](Self::enable_raw) or
    /// [`enable_cbreak`](Self::enable_cbreak).
    pub fn open() -> io::Result<Self> {
        match File::options().read(true).write(true).open("/dev/tty") {
            Ok(tty) => Self::from_file(tty),
            Err(_) => Self::from_file(io::stdin().as_fd().try_clone_to_owned()?.into()),
        }
    }

    /// Uses an already open terminal device.
    pub fn from_file(tty: File) -> io::Result<Self> {
        if !tty.is_terminal() {
            return Err(io::Error::new(ErrorKind::Unsupported, "not a terminal"));
        }
        let (resized, on_resize) = UnixStream::pair()?;
        resized.set_nonblocking(true)?;
        let signal = low_level::pipe::register(SIGWINCH, on_resize)?;
        Ok(Self {
            tty,
            parser: Parser::new(),
            last_feed: Instant::now(),
            queued: VecDeque::new(),
            eof: false,
            resized,
            signal,
            original: None,
            alt_screen: false,
            mouse: false,
            pixels: false,
            closed: false,
        })
    }

    /// A separate handle for writing to the terminal, for use on another
    /// thread. It is unbuffered.
    pub fn writer(&self) -> io::Result<File> {
        self.tty.try_clone()
    }

    /// Does what dropping does, but reports an error if restoring the
    /// terminal fails.
    pub fn close(mut self) -> io::Result<()> {
        self.shut_down()
    }

    fn shut_down(&mut self) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        low_level::unregister(self.signal);

        // Before the terminal goes back to echoing the reports these modes
        // produce. The alternate screen only if entered: leaving it also
        // restores the saved cursor position, which moves the cursor even
        // from the normal screen.
        let mut out = format!(
            "{}{}{}{}",
            ansi::mouse_pixels(false),
            ansi::mouse_tracking(false),
            ansi::bracketed_paste(false),
            ansi::focus_reporting(false)
        );
        if self.alt_screen {
            out += &ansi::alt_screen(false).to_string();
        }
        out += &format!("{}{}", ansi::cursor_visible(true), ansi::reset());
        let sent = self.tty.write_all(out.as_bytes());
        self.restore().and(sent)
    }

    // --- mode of the tty ---

    /// Switches to raw mode: every byte arrives as typed, nothing is echoed,
    /// and Ctrl-C is a key like any other.
    pub fn enable_raw(&mut self) -> io::Result<()> {
        self.set_raw(false)
    }

    /// Switches to raw mode, except that Ctrl-C and the like still send
    /// signals.
    pub fn enable_cbreak(&mut self) -> io::Result<()> {
        self.set_raw(true)
    }

    fn set_raw(&mut self, signals: bool) -> io::Result<()> {
        // From the original, so that switching between the two modes keeps
        // what `restore` has to go back to.
        let original = match self.original.take() {
            Some(original) => original,
            None => termios::tcgetattr(&self.tty)?,
        };
        let mut raw = original.clone();
        raw.make_raw();
        raw.local_modes.set(LocalModes::ISIG, signals);
        let done = termios::tcsetattr(&self.tty, OptionalActions::Now, &raw);
        self.original = Some(original);
        Ok(done?)
    }

    /// Goes back to the mode the terminal was in before raw or cbreak mode.
    pub fn restore(&mut self) -> io::Result<()> {
        if let Some(original) = &self.original {
            termios::tcsetattr(&self.tty, OptionalActions::Now, original)?;
            self.original = None;
        }
        Ok(())
    }

    /// The size in cells.
    pub fn size(&self) -> io::Result<Size> {
        let size = termios::tcgetwinsize(&self.tty)?;
        Ok(Size {
            cols: size.ws_col,
            rows: size.ws_row,
        })
    }

    // --- instructions ---

    /// Writes `what`, such as a sequence from [`ansi`], in one go.
    pub fn send(&mut self, what: impl Display) -> io::Result<()> {
        self.tty.write_all(what.to_string().as_bytes())
    }

    /// Runs `draw` with the terminal holding its output back, so that a
    /// screen update made of several writes shows up all at once. A terminal
    /// that doesn't support this draws as it goes.
    pub fn sync_update<T>(
        &mut self,
        draw: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        self.send(ansi::synchronized_output(true))?;
        let drawn = draw(self);
        // Even if drawing failed, or the terminal would stay frozen.
        let ended = self.send(ansi::synchronized_output(false));
        let drawn = drawn?;
        ended.map(|()| drawn)
    }

    // --- modes ---

    /// Switches to the alternate screen, leaving the normal one untouched.
    pub fn enter_alt_screen(&mut self) -> io::Result<()> {
        if !self.alt_screen {
            self.send(ansi::alt_screen(true))?;
            self.alt_screen = true;
        }
        Ok(())
    }

    /// Goes back to the normal screen.
    pub fn leave_alt_screen(&mut self) -> io::Result<()> {
        if self.alt_screen {
            self.send(ansi::alt_screen(false))?;
            self.alt_screen = false;
        }
        Ok(())
    }

    /// Turns mouse events on or off.
    pub fn set_mouse(&mut self, on: bool) -> io::Result<()> {
        self.send(ansi::mouse_tracking(on))?;
        self.mouse = on;
        Ok(())
    }

    /// Makes mouse events carry pixel positions, marked by
    /// [`MouseEvent::pixels`](crate::MouseEvent::pixels). It needs
    /// [`set_mouse`](Self::set_mouse) as well.
    ///
    /// A terminal without this mode (1016) ignores it and keeps reporting
    /// cells, which the reports don't show, so check with
    /// [`query_mode`](Self::query_mode) first.
    pub fn set_mouse_pixels(&mut self, on: bool) -> io::Result<()> {
        if self.pixels != on {
            self.send(ansi::mouse_pixels(on))?;
            if !on && self.mouse {
                self.send(ansi::mouse_tracking(true))?;
            }
            self.pixels = on;
            self.parser.set_mouse_pixels(on);
        }
        Ok(())
    }

    /// Turns bracketed paste on or off: whether pasted text arrives as
    /// [`Event::Paste`] or as typing.
    pub fn set_bracketed_paste(&mut self, on: bool) -> io::Result<()> {
        self.send(ansi::bracketed_paste(on))
    }

    /// Turns [`Event::Focus`] on or off.
    pub fn set_focus_reporting(&mut self, on: bool) -> io::Result<()> {
        self.send(ansi::focus_reporting(on))
    }

    // --- events ---

    /// Waits for the next event. Fails with [`ErrorKind::UnexpectedEof`]
    /// once the terminal is gone.
    pub fn read_event(&mut self) -> io::Result<Event> {
        loop {
            if let Some(event) = self.event_before(None)? {
                return Ok(event);
            }
        }
    }

    /// Waits up to `timeout` for the next event. With a zero timeout it only
    /// returns what is already there.
    pub fn poll_event(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        // A timeout too long to represent is as good as none.
        self.event_before(Instant::now().checked_add(timeout))
    }

    fn event_before(&mut self, deadline: Option<Instant>) -> io::Result<Option<Event>> {
        match self.queued.pop_front() {
            Some(event) => Ok(Some(event)),
            None => self.next_event(deadline),
        }
    }

    /// Reads the next event from the terminal itself, past any queued ones.
    fn next_event(&mut self, deadline: Option<Instant>) -> io::Result<Option<Event>> {
        loop {
            if let Some(event) = self.parser.next_event() {
                return Ok(Some(event));
            }
            if self.eof {
                // Nothing can follow a pending key any more.
                return match self.parser.flush() {
                    Some(event) => Ok(Some(event)),
                    None => Err(ErrorKind::UnexpectedEof.into()),
                };
            }

            let escape = self
                .parser
                .pending()
                .then(|| self.last_feed + ESCAPE_TIMEOUT);
            let until = escape.into_iter().chain(deadline).min();
            let [input, resized] = wait_readable([self.tty.as_fd(), self.resized.as_fd()], until)?;
            if resized {
                // Several changes may be waiting. Only the size now matters.
                while matches!(self.resized.read(&mut [0; 64]), Ok(n) if n > 0) {}
                return self.size().map(|size| Some(Event::Resize(size)));
            }
            if input {
                self.read_input()?;
                continue;
            }
            let now = Instant::now();
            if escape.is_some_and(|at| at <= now) {
                return Ok(self.parser.flush());
            }
            if deadline.is_some_and(|at| at <= now) {
                return Ok(None);
            }
        }
    }

    fn read_input(&mut self) -> io::Result<()> {
        let mut buf = [0; 4096];
        match self.tty.read(&mut buf) {
            Ok(0) => self.eof = true,
            Ok(n) => {
                self.parser.feed(&buf[..n]);
                self.last_feed = Instant::now();
            }
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
            // How Linux reports that the other end is gone.
            Err(e) if e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => {
                self.eof = true;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    // --- queries ---

    /// Sends `question` and passes what arrives to `answer` until it returns
    /// something. Events it hands back (typing, a resize) are kept for
    /// `read_event`.
    fn query<T>(
        &mut self,
        question: impl Display,
        mut answer: impl FnMut(Event) -> Answer<T>,
    ) -> io::Result<T> {
        self.send(question)?;
        let deadline = Instant::now() + QUERY_TIMEOUT;
        loop {
            let Some(event) = self.next_event(Some(deadline))? else {
                return Err(io::Error::new(
                    ErrorKind::TimedOut,
                    "the terminal did not reply to a query",
                ));
            };
            match answer(event) {
                Answer::Done(value) => return Ok(value),
                Answer::Partial => {}
                Answer::Other(event) => self.queued.push_back(event),
            }
        }
    }

    /// Asks where the cursor is: row, then column, starting at 1. Like every
    /// query, it fails with [`ErrorKind::TimedOut`] if the terminal doesn't
    /// answer within a second, and keeps other events that arrive meanwhile
    /// for [`read_event`](Self::read_event).
    pub fn query_cursor(&mut self) -> io::Result<(u32, u32)> {
        self.query(ansi::query_cursor_position(), |event| match event {
            Event::CursorPosition { row, col } => Answer::Done((row, col)),
            other => Answer::Other(other),
        })
    }

    /// Asks for the foreground or background color.
    pub fn query_color(&mut self, target: ColorTarget) -> io::Result<ColorReport> {
        let question = match target {
            ColorTarget::Foreground => ansi::query_fg_color().to_string(),
            ColorTarget::Background => ansi::query_bg_color().to_string(),
        };
        self.query(question, |event| match event {
            Event::Color(color) if color.target == target => Answer::Done(color),
            other => Answer::Other(other),
        })
    }

    /// Asks whether the terminal knows a DEC private mode, such as 2026 for
    /// synchronized output, and what state it is in.
    ///
    /// The question is followed by a device attributes query, which nearly
    /// every terminal answers, so one that ignores mode queries is reported
    /// as [`ModeState::Unknown`] right away instead of after a timeout.
    pub fn query_mode(&mut self, mode: u16) -> io::Result<ModeState> {
        let mut state = ModeState::Unknown;
        let question = format!(
            "{}{}",
            ansi::query_mode(mode),
            ansi::query_device_attributes()
        );
        self.query(question, |event| match event {
            Event::Mode(report) if report.private && report.mode == mode.into() => {
                state = report.state;
                Answer::Partial
            }
            Event::DeviceAttributes(da) if !da.secondary => Answer::Done(state),
            other => Answer::Other(other),
        })
    }
}

/// What a query makes of an event.
enum Answer<T> {
    Done(T),
    Partial,
    Other(Event),
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.shut_down();
    }
}

/// Writes go straight to the terminal, unbuffered.
impl Write for Terminal {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tty.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Waits until one of `fds` is readable (which includes end of file) or
/// `until` has passed, and reports which are. A signal can end the wait
/// early.
///
/// It uses select because poll and kqueue don't support `/dev/tty` on macOS.
fn wait_readable(fds: [BorrowedFd<'_>; 2], until: Option<Instant>) -> io::Result<[bool; 2]> {
    use rustix::event::{FdSetElement, fd_set_insert, fd_set_num_elements, select};

    let raw = fds.map(|fd| fd.as_raw_fd());
    let bound = raw[0].max(raw[1]) + 1;
    let mut set = vec![FdSetElement::default(); fd_set_num_elements(fds.len(), bound)];
    for fd in raw {
        fd_set_insert(&mut set, fd);
    }
    let timeout = until.map(|until| {
        let left = until.saturating_duration_since(Instant::now());
        Timespec {
            // Waking up early, after a day, is harmless: callers check the
            // time themselves.
            tv_sec: left.as_secs().min(86_400) as _,
            tv_nsec: left.subsec_nanos() as _,
        }
    });

    // SAFETY: `set` holds only the two descriptors in `fds`, which are
    // borrowed and so stay open, and it has the length select asks for.
    #[allow(unsafe_code)]
    let ready = unsafe { select(bound, Some(&mut set), None, None, timeout.as_ref()) };
    match ready {
        Ok(0) | Err(rustix::io::Errno::INTR) => Ok([false; 2]),
        Ok(_) => {
            let is_ready = |fd| rustix::event::FdSetIter::new(&set).any(|ready| ready == fd);
            Ok(raw.map(is_ready))
        }
        Err(e) => Err(e.into()),
    }
}
