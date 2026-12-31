use crate::event::*;

/// The most parameter bytes one CSI sequence can have.
pub const MAX_CSI: usize = 4 << 10;
/// The longest body one OSC, DCS or APC string can have.
pub const MAX_STRING: usize = 64 << 10;
/// The most text one paste can hold. The rest is cut off.
pub const MAX_PASTE: usize = 16 << 20;

const BEL: u8 = 0x07;
const CAN: u8 = 0x18; // CAN and SUB abort a sequence
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
const PASTE_END: &[u8] = b"\x1b[201~";

/// Turns the bytes a terminal sends into [`Event`]s.
///
/// [`feed`](Self::feed) it whatever was read, then take events from
/// [`next_event`](Self::next_event) until there are none. How the input is
/// split into reads doesn't matter.
///
/// Everything a terminal sends is untrusted, so what the parser holds on to
/// is limited: see [`MAX_CSI`], [`MAX_STRING`] and [`MAX_PASTE`]. A sequence
/// over its limit is ignored.
#[derive(Debug, Default)]
pub struct Parser {
    buf: Vec<u8>,
    pos: usize,
    paste: Option<PasteBuf>,
    skip: Option<Skip>,
    pixels: bool,
}

#[derive(Debug, Default)]
struct PasteBuf {
    text: Vec<u8>,
    truncated: bool,
}

/// The kind of oversized sequence being discarded.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Skip {
    Csi,
    Osc,
    String,
}

/// What was found at the start of the input. The number is how many bytes
/// it takes up.
enum Step {
    Incomplete,
    Event(Event, usize),
    Ignore(usize),
    PasteStart(usize),
    Oversized(Skip, usize),
}

impl Step {
    fn maybe(event: Option<Event>, n: usize) -> Self {
        match event {
            Some(event) => Self::Event(event, n),
            None => Self::Ignore(n),
        }
    }
}

impl Parser {
    /// A parser with nothing in it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds bytes read from the terminal.
    pub fn feed(&mut self, data: &[u8]) {
        self.buf.drain(..self.pos);
        self.pos = 0;
        self.buf.extend_from_slice(data);
    }

    /// Says whether the terminal is reporting mouse positions in pixels
    /// (mode 1016), which the reports themselves don't show. It only marks
    /// the events that follow.
    pub fn set_mouse_pixels(&mut self, on: bool) {
        self.pixels = on;
    }

    /// Returns the next complete event, or `None` if more input is needed.
    pub fn next_event(&mut self) -> Option<Event> {
        while self.pos < self.buf.len() {
            if self.paste.is_some() {
                let (paste, n) = self.paste_text();
                self.pos += n;
                if paste.is_some() {
                    return paste.map(Event::Paste);
                }
                if n == 0 {
                    return None;
                }
                continue;
            }

            let input = &self.buf[self.pos..];
            if let Some(kind) = self.skip {
                let (n, done) = skip(input, kind);
                self.pos += n;
                if !done {
                    return None;
                }
                self.skip = None;
                continue;
            }

            match step(input, self.pixels) {
                Step::Incomplete => return None,
                Step::Event(event, n) => {
                    self.pos += n;
                    return Some(event);
                }
                Step::Ignore(n) => self.pos += n,
                Step::PasteStart(n) => {
                    self.pos += n;
                    self.paste = Some(PasteBuf::default());
                }
                Step::Oversized(kind, n) => {
                    self.pos += n;
                    self.skip = Some(kind);
                }
            }
        }
        None
    }

    /// Whether the input so far could be either a keypress or the start of
    /// something longer: a lone ESC is the Escape key or the first byte of
    /// anything, and ESC followed by `[`, `O`, `]`, `P` or `_` is Alt+that
    /// key or an introducer.
    ///
    /// The bytes alone can't settle it, only time can, so the caller decides
    /// how long to wait for more input before calling [`flush`](Self::flush).
    pub fn pending(&self) -> bool {
        self.paste.is_none()
            && matches!(
                self.buf[self.pos..],
                [ESC] | [ESC, b'[' | b'O' | b']' | b'P' | b'_']
            )
    }

    /// Takes a [`pending`](Self::pending) input for the keypress it is if
    /// nothing follows it. Does nothing if there is none.
    pub fn flush(&mut self) -> Option<Event> {
        if !self.pending() {
            return None;
        }
        let key = match self.buf[self.pos..] {
            [ESC, c] => KeyEvent::new(KeyCode::Char(c.into()), Modifiers::ALT),
            _ => KeyCode::Escape.into(),
        };
        self.pos = self.buf.len();
        self.skip = None;
        Some(Event::Key(key))
    }

    /// Moves input into the paste, up to its end marker. Returns the paste
    /// if it is complete, and how much input was used.
    fn paste_text(&mut self) -> (Option<Paste>, usize) {
        let input = &self.buf[self.pos..];
        let Some(paste) = &mut self.paste else {
            return (None, 0);
        };

        // Everything up to the first ESC that is, or could still become, the
        // end marker.
        let end = (0..input.len())
            .find(|&i| {
                let rest = &input[i..];
                rest.starts_with(PASTE_END) || PASTE_END.starts_with(rest)
            })
            .unwrap_or(input.len());

        let room = MAX_PASTE - paste.text.len();
        paste.truncated |= end > room;
        paste.text.extend_from_slice(&input[..end.min(room)]);

        if !input[end..].starts_with(PASTE_END) {
            return (None, end);
        }
        let done = self.paste.take().map(|p| Paste {
            text: String::from_utf8(p.text)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
            truncated: p.truncated,
        });
        (done, end + PASTE_END.len())
    }
}

/// Returns how much of `input` belongs to the oversized sequence being
/// discarded, and whether its end was reached.
fn skip(input: &[u8], kind: Skip) -> (usize, bool) {
    for (i, &b) in input.iter().enumerate() {
        match b {
            ESC if kind == Skip::Csi => return (i, true),
            ESC => {
                return match input.get(i + 1) {
                    None => (i, false), // may be the terminator
                    Some(b'\\') => (i + 2, true),
                    Some(_) => (i, true),
                };
            }
            CAN | SUB => return (i + 1, true),
            BEL if kind == Skip::Osc => return (i + 1, true),
            0x40..=0x7e if kind == Skip::Csi => return (i + 1, true),
            _ => {}
        }
    }
    (input.len(), false)
}

fn step(input: &[u8], pixels: bool) -> Step {
    if input[0] != ESC {
        return match key(input) {
            Scan::Incomplete => Step::Incomplete,
            Scan::Invalid => Step::Ignore(1),
            Scan::Key(key, n) => Step::Event(Event::Key(key), n),
        };
    }
    let Some(&second) = input.get(1) else {
        return Step::Incomplete;
    };
    match second {
        b'[' => csi(input, pixels),
        b'O' => match input.get(2) {
            None => Step::Incomplete,
            Some(&b) => Step::maybe(ss3(b).map(|code| Event::Key(code.into())), 3),
        },
        b']' => string(input, Skip::Osc, osc),
        b'P' => string(input, Skip::String, |body| Some(Event::Dcs(body.to_vec()))),
        b'_' => string(input, Skip::String, |body| Some(Event::Apc(body.to_vec()))),
        // The second ESC may start a sequence of its own, so the first can
        // only have been the Escape key.
        ESC => Step::Event(Event::Key(KeyCode::Escape.into()), 1),
        _ => match key(&input[1..]) {
            Scan::Incomplete => Step::Incomplete,
            Scan::Invalid => Step::Event(Event::Key(KeyCode::Escape.into()), 1),
            Scan::Key(mut key, n) => {
                key.modifiers |= Modifiers::ALT;
                Step::Event(Event::Key(key), 1 + n)
            }
        },
    }
}

enum Scan {
    Incomplete,
    Invalid,
    Key(KeyEvent, usize),
}

/// Reads the single unescaped key at the start of `input`.
fn key(input: &[u8]) -> Scan {
    let ctrl = |c: u8| Scan::Key(KeyEvent::new(KeyCode::Char(c.into()), Modifiers::CTRL), 1);
    match input[0] {
        0x08 | 0x7f => Scan::Key(KeyCode::Backspace.into(), 1),
        b'\t' => Scan::Key(KeyCode::Tab.into(), 1),
        b'\n' | b'\r' => Scan::Key(KeyCode::Enter.into(), 1),
        0x00 => ctrl(b' '),
        b @ 0x01..=0x1a => ctrl(b - 1 + b'a'),
        b @ 0x1b..=0x1f => ctrl(b + 0x40),
        _ => {
            let input = &input[..input.len().min(4)];
            let valid = match std::str::from_utf8(input) {
                Ok(s) => s,
                Err(e) if e.valid_up_to() > 0 => {
                    std::str::from_utf8(&input[..e.valid_up_to()]).unwrap_or_default()
                }
                Err(e) if e.error_len().is_none() => return Scan::Incomplete,
                Err(_) => return Scan::Invalid,
            };
            match valid.chars().next() {
                Some(c) => Scan::Key(KeyCode::Char(c).into(), c.len_utf8()),
                None => Scan::Invalid,
            }
        }
    }
}

fn ss3(b: u8) -> Option<KeyCode> {
    letter_key(b).or(match b {
        b'R' => Some(KeyCode::F(3)),
        _ => None,
    })
}

/// The keys that end in the same letter after both SS3 and CSI.
fn letter_key(b: u8) -> Option<KeyCode> {
    Some(match b {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'S' => KeyCode::F(4),
        _ => return None,
    })
}

fn csi(input: &[u8], pixels: bool) -> Step {
    for (i, &b) in input.iter().enumerate().skip(2) {
        match b {
            ESC => return Step::Ignore(i), // aborted by the start of another sequence
            CAN | SUB => return Step::Ignore(i + 1),
            0x40..=0x7e => {
                let body = &input[2..i];
                if b == b'~' && number(field(body, 0)) == 200 {
                    return Step::PasteStart(i + 1);
                }
                return Step::maybe(csi_event(body, b, pixels), i + 1);
            }
            _ if i - 2 >= MAX_CSI => return Step::Oversized(Skip::Csi, i),
            _ => {}
        }
    }
    Step::Incomplete
}

fn csi_event(body: &[u8], last: u8, pixels: bool) -> Option<Event> {
    let key = |code, extra| {
        let (modifiers, action) = modifiers(body);
        Some(Event::Key(KeyEvent {
            code,
            modifiers: modifiers | extra,
            action,
        }))
    };
    if let Some(code) = letter_key(last) {
        return key(code, Modifiers::NONE);
    }
    match last {
        b'Z' => key(KeyCode::Tab, Modifiers::SHIFT),
        b'~' => match number(field(body, 0)) {
            // xterm's modifyOtherKeys: "27;mods;code"
            27 if fields(body).count() > 2 => {
                let code = key_from_code(number(field(body, 2)))?;
                Some(Event::Key(KeyEvent::new(code, modifiers(body).0)))
            }
            n => key(tilde_key(n)?, Modifiers::NONE),
        },
        b'u' => code_key(body),
        b'I' => Some(Event::Focus(true)),
        b'O' => Some(Event::Focus(false)),
        // Modified F3 looks exactly the same.
        b'R' if fields(body).count() < 2 => Some(Event::CursorPosition { row: 1, col: 1 }),
        b'R' => Some(Event::CursorPosition {
            row: number(field(body, 0)),
            col: number(field(body, 1)),
        }),
        b'M' | b'm' => mouse(body.strip_prefix(b"<")?, last == b'm', pixels),
        b'c' => {
            let secondary = body.first() == Some(&b'>');
            let body = body
                .strip_prefix(b"?")
                .or(body.strip_prefix(b">"))
                .unwrap_or(body);
            let params = fields(body).filter(|f| !f.is_empty()).map(number).collect();
            Some(Event::DeviceAttributes(DeviceAttributes {
                secondary,
                params,
            }))
        }
        b'y' => mode_report(body.strip_suffix(b"$")?),
        _ => None,
    }
}

fn tilde_key(n: u32) -> Option<KeyCode> {
    Some(match n {
        1 | 7 => KeyCode::Home,
        2 => KeyCode::Insert,
        3 => KeyCode::Delete,
        4 | 8 => KeyCode::End,
        5 => KeyCode::PageUp,
        6 => KeyCode::PageDown,
        11..=15 => KeyCode::F(n as u8 - 10),
        17..=21 => KeyCode::F(n as u8 - 11),
        23 | 24 => KeyCode::F(n as u8 - 12),
        _ => return None,
    })
}

/// Reads the body of `CSI code:shifted:base ; mods:type u`, the kitty
/// keyboard protocol's (and before it, fixterms') key report.
fn code_key(body: &[u8]) -> Option<Event> {
    if !body.first()?.is_ascii_digit() {
        return None; // "CSI ? flags u" reports the protocol's state, not a key
    }
    let (modifiers, action) = modifiers(body);
    let mut codes = field(body, 0).split(|&b| b == b':');
    let base = codes.next()?;
    let shifted = codes
        .next()
        .filter(|c| !c.is_empty() && modifiers.contains(Modifiers::SHIFT));
    let code = key_from_code(number(shifted.unwrap_or(base)))?;
    Some(Event::Key(KeyEvent {
        code,
        modifiers,
        action,
    }))
}

/// Maps a code from an extended key report. `None` is a key without a name
/// here, such as a media key or a modifier on its own.
fn key_from_code(code: u32) -> Option<KeyCode> {
    /// The keypad, from 57399 on.
    const KEYPAD: [KeyCode; 28] = {
        use KeyCode::*;
        [
            Char('0'),
            Char('1'),
            Char('2'),
            Char('3'),
            Char('4'),
            Char('5'),
            Char('6'),
            Char('7'),
            Char('8'),
            Char('9'),
            Char('.'),
            Char('/'),
            Char('*'),
            Char('-'),
            Char('+'),
            Enter,
            Char('='),
            Char(','),
            Left,
            Right,
            Up,
            Down,
            PageUp,
            PageDown,
            Home,
            End,
            Insert,
            Delete,
        ]
    };
    match code {
        9 => Some(KeyCode::Tab),
        13 => Some(KeyCode::Enter),
        27 => Some(KeyCode::Escape),
        8 | 127 => Some(KeyCode::Backspace),
        0..=0x1f => None,
        0xe000..=0xf8ff => KEYPAD.get(code.checked_sub(57399)? as usize).copied(),
        _ => char::from_u32(code).map(KeyCode::Char),
    }
}

/// Reads the second parameter of a key report: modifiers, then in the kitty
/// protocol a colon and what happened to the key.
fn modifiers(body: &[u8]) -> (Modifiers, KeyAction) {
    let param = field(body, 1);
    let action = match param
        .iter()
        .position(|&b| b == b':')
        .map(|i| number(&param[i + 1..]))
    {
        Some(2) => KeyAction::Repeat,
        Some(3) => KeyAction::Release,
        _ => KeyAction::Press,
    };
    (Modifiers::from_param(number(param)), action)
}

fn mouse(body: &[u8], release: bool, pixels: bool) -> Option<Event> {
    if fields(body).count() < 3 {
        return None;
    }
    let bits = number(field(body, 0));
    let mut modifiers = Modifiers::NONE;
    for (bit, modifier) in [
        (4, Modifiers::SHIFT),
        (8, Modifiers::ALT),
        (16, Modifiers::CTRL),
    ] {
        if bits & bit != 0 {
            modifiers |= modifier;
        }
    }

    let low = bits & 3;
    let wheel = bits & 64 != 0;
    let button = match (wheel, bits & 128 != 0, low) {
        (true, _, 0) => MouseButton::WheelUp,
        (true, _, 1) => MouseButton::WheelDown,
        (true, _, 2) => MouseButton::WheelLeft,
        (true, _, _) => MouseButton::WheelRight,
        (_, true, 0) => MouseButton::Back,
        (_, true, 1) => MouseButton::Forward,
        (_, false, 0) => MouseButton::Left,
        (_, false, 1) => MouseButton::Middle,
        (_, false, 2) => MouseButton::Right,
        _ => MouseButton::None,
    };
    let action = match (wheel, release, bits & 32 != 0) {
        (true, ..) => MouseAction::Press,
        (_, true, _) => MouseAction::Release,
        (_, _, true) if low == 3 => MouseAction::Motion,
        (_, _, true) => MouseAction::Drag,
        _ => MouseAction::Press,
    };
    Some(Event::Mouse(MouseEvent {
        x: number(field(body, 1)),
        y: number(field(body, 2)),
        pixels,
        button,
        action,
        modifiers,
    }))
}

fn mode_report(body: &[u8]) -> Option<Event> {
    let private = body.first() == Some(&b'?');
    let body = body.strip_prefix(b"?").unwrap_or(body);
    let split = body.iter().position(|&b| b == b';')?;
    let state = match number(&body[split + 1..]) {
        0 => ModeState::Unknown,
        1 => ModeState::Set,
        2 => ModeState::Reset,
        3 => ModeState::PermanentlySet,
        4 => ModeState::PermanentlyReset,
        _ => return None,
    };
    Some(Event::Mode(ModeReport {
        mode: number(&body[..split]),
        private,
        state,
    }))
}

/// Reads the string sequence at the start of `input`, up to its terminator:
/// ST, or for an OSC also BEL.
fn string(input: &[u8], kind: Skip, event: impl Fn(&[u8]) -> Option<Event>) -> Step {
    for (i, &b) in input.iter().enumerate().skip(2) {
        match b {
            BEL if kind == Skip::Osc => return Step::maybe(event(&input[2..i]), i + 1),
            ESC => {
                return match input.get(i + 1) {
                    None => Step::Incomplete,
                    Some(b'\\') => Step::maybe(event(&input[2..i]), i + 2),
                    Some(_) => Step::Ignore(i), // aborted by another sequence
                };
            }
            CAN | SUB => return Step::Ignore(i + 1),
            _ if i - 2 >= MAX_STRING => return Step::Oversized(kind, i),
            _ => {}
        }
    }
    Step::Incomplete
}

/// Reads an OSC reply. Only foreground and background colors mean anything
/// here so far.
fn osc(body: &[u8]) -> Option<Event> {
    let split = body.iter().position(|&b| b == b';')?;
    let target = match number(&body[..split]) {
        10 => ColorTarget::Foreground,
        11 => ColorTarget::Background,
        _ => return None,
    };
    let spec = std::str::from_utf8(&body[split + 1..])
        .ok()?
        .strip_prefix("rgb:")?;
    let mut channels = spec.split('/').map(|c| {
        // from_str_radix would accept a sign.
        if c.starts_with('+') {
            None
        } else {
            u16::from_str_radix(c, 16).ok()
        }
    });
    let (r, g, b) = (channels.next()??, channels.next()??, channels.next()??);
    if channels.next().is_some() {
        return None;
    }
    Some(Event::Color(ColorReport { target, r, g, b }))
}

fn fields(body: &[u8]) -> impl Iterator<Item = &[u8]> {
    body.split(|&b| b == b';')
}

/// The `n`th parameter, empty if there are fewer.
fn field(body: &[u8], n: usize) -> &[u8] {
    fields(body).nth(n).unwrap_or_default()
}

/// Reads the digits at the start of `b`, giving up on more than any real
/// value needs instead of overflowing.
fn number(b: &[u8]) -> u32 {
    b.iter().take_while(|b| b.is_ascii_digit()).fold(0, |n, b| {
        if n > 1_000_000 {
            n
        } else {
            n * 10 + u32::from(b - b'0')
        }
    })
}
