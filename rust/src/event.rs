use std::fmt;
use std::ops::{BitOr, BitOrAssign};

/// Something the terminal reported.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// Keyboard input.
    Key(KeyEvent),
    /// Mouse input, when mouse tracking is on.
    Mouse(MouseEvent),
    /// Pasted text, when bracketed paste is on.
    Paste(Paste),
    /// The terminal's size changed. This is the size it has now.
    Resize(Size),
    /// The terminal gained or lost focus, when focus reporting is on.
    Focus(bool),
    /// The reply to a cursor position query, starting at 1.
    CursorPosition {
        /// Row, from the top.
        row: u32,
        /// Column, from the left.
        col: u32,
    },
    /// The reply to a device attributes query.
    DeviceAttributes(DeviceAttributes),
    /// The reply to a foreground or background color query.
    Color(ColorReport),
    /// The reply to a mode query (DECRQM).
    Mode(ModeReport),
    /// A device control string, such as an XTGETTCAP or XTVERSION reply:
    /// everything between the introducer and the terminator.
    Dcs(Vec<u8>),
    /// An application program command, such as a kitty graphics reply:
    /// everything between the introducer and the terminator.
    Apc(Vec<u8>),
}

/// A key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[allow(missing_docs)]
pub enum KeyCode {
    /// A key that types a character.
    Char(char),
    /// A function key, from 1.
    F(u8),
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Backspace,
    Tab,
    Enter,
    Escape,
}

/// What happened to a key. Terminals only report anything but `Press` when
/// asked to, through the kitty keyboard protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum KeyAction {
    #[default]
    Press,
    Repeat,
    Release,
}

/// Keyboard input. Ctrl+letter is the plain letter with
/// [`Modifiers::CTRL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    /// The key.
    pub code: KeyCode,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// Whether it was pressed, repeated or released.
    pub action: KeyAction,
}

impl KeyEvent {
    /// A press of `code` with `modifiers` held.
    pub const fn new(code: KeyCode, modifiers: Modifiers) -> Self {
        Self {
            code,
            modifiers,
            action: KeyAction::Press,
        }
    }
}

impl From<KeyCode> for KeyEvent {
    fn from(code: KeyCode) -> Self {
        Self::new(code, Modifiers::NONE)
    }
}

/// A set of modifier keys, combined with `|`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifiers.
    pub const NONE: Self = Self(0);
    /// Shift.
    pub const SHIFT: Self = Self(1);
    /// Alt, or Option.
    pub const ALT: Self = Self(2);
    /// Control.
    pub const CTRL: Self = Self(4);
    /// Super, Windows or Command.
    pub const META: Self = Self(8);

    /// Whether every modifier in `other` is in this set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether the set is empty.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Decodes a modifier parameter, which is 1 plus a bit field in the
    /// same order as this one. Higher bits are lock keys.
    pub(crate) const fn from_param(n: u32) -> Self {
        Self((n.saturating_sub(1) & 0xf) as u8)
    }
}

impl BitOr for Modifiers {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl fmt::Debug for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("NONE");
        }
        let names = [
            (Self::SHIFT, "SHIFT"),
            (Self::ALT, "ALT"),
            (Self::CTRL, "CTRL"),
            (Self::META, "META"),
        ];
        let mut first = true;
        for (_, name) in names.into_iter().filter(|(m, _)| self.contains(*m)) {
            if !first {
                f.write_str(" | ")?;
            }
            f.write_str(name)?;
            first = false;
        }
        Ok(())
    }
}

/// A mouse button or wheel direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum MouseButton {
    /// No button, or one without a name here.
    None,
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Back,
    Forward,
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum MouseAction {
    Press,
    Release,
    /// Moved with a button held.
    Drag,
    /// Moved with no button held.
    Motion,
}

/// Mouse input. `x` and `y` start at 1 and count columns and rows, or pixels
/// if `pixels` is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub struct MouseEvent {
    pub x: u32,
    pub y: u32,
    pub pixels: bool,
    pub button: MouseButton,
    pub action: MouseAction,
    pub modifiers: Modifiers,
}

/// Pasted text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paste {
    /// The text. Invalid UTF-8 is replaced with U+FFFD.
    pub text: String,
    /// The paste was longer than [`MAX_PASTE`](crate::MAX_PASTE) bytes and
    /// `text` is only its beginning.
    pub truncated: bool,
}

/// A terminal's size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// A device attributes reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceAttributes {
    /// Whether this answers the secondary query (terminal type and version)
    /// and not the primary one (capabilities).
    pub secondary: bool,
    /// The numbers in the reply.
    pub params: Vec<u32>,
}

/// A terminal's foreground or background color. Most terminals report 16
/// bits per channel and some fewer; the values are as reported, not scaled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub struct ColorReport {
    pub target: ColorTarget,
    pub r: u16,
    pub g: u16,
    pub b: u16,
}

/// Which color a [`ColorReport`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum ColorTarget {
    Foreground,
    Background,
}

/// A terminal's answer about one mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModeReport {
    /// The mode's number.
    pub mode: u32,
    /// Whether it is a DEC private mode, the kind written with a `?`.
    pub private: bool,
    /// The state it is in.
    pub state: ModeState,
}

/// The state of a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum ModeState {
    /// The terminal doesn't have this mode.
    Unknown,
    Set,
    Reset,
    PermanentlySet,
    PermanentlyReset,
}
