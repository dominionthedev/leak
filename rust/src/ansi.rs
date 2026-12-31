//! Sequences that tell a terminal what to do.
//!
//! Each function returns a value that implements [`Display`], so it can be
//! written anywhere without allocating:
//!
//! ```
//! use leak::ansi;
//! let s = format!("{}{}hi{}", ansi::cursor_position(1, 1), ansi::bold(true), ansi::reset());
//! assert_eq!(s, "\x1b[1;1H\x1b[1mhi\x1b[0m");
//! ```
//!
//! Rows and columns start at 1.

use std::fmt::{self, Display, Formatter, Write};

struct Seq<F>(F);

impl<F: Fn(&mut Formatter<'_>) -> fmt::Result> Display for Seq<F> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        (self.0)(f)
    }
}

macro_rules! sequences {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => $($fmt:expr),+;)*) => {$(
        $(#[$doc])*
        pub fn $name($($arg: $ty),*) -> impl Display {
            Seq(move |f: &mut Formatter<'_>| write!(f, $($fmt),+))
        }
    )*};
}

sequences! {
    /// Moves the cursor up `n` rows.
    cursor_up(n: u16) => "\x1b[{n}A";
    /// Moves the cursor down `n` rows.
    cursor_down(n: u16) => "\x1b[{n}B";
    /// Moves the cursor right `n` columns.
    cursor_forward(n: u16) => "\x1b[{n}C";
    /// Moves the cursor left `n` columns.
    cursor_back(n: u16) => "\x1b[{n}D";
    /// Moves the cursor to the start of the line `n` rows down.
    cursor_next_line(n: u16) => "\x1b[{n}E";
    /// Moves the cursor to the start of the line `n` rows up.
    cursor_prev_line(n: u16) => "\x1b[{n}F";
    /// Moves the cursor to column `col`.
    cursor_column(col: u16) => "\x1b[{col}G";
    /// Moves the cursor to `row`, `col`.
    cursor_position(row: u16, col: u16) => "\x1b[{row};{col}H";
    /// Saves the cursor's position and style.
    cursor_save() => "\x1b7";
    /// Goes back to the saved cursor.
    cursor_restore() => "\x1b8";
    /// Sets the cursor's shape: 0 default, 1-2 block, 3-4 underline, 5-6
    /// bar. Of each pair the odd one blinks.
    cursor_style(style: u8) => "\x1b[{style} q";

    /// Erases below the cursor (0), above it (1), the screen (2), or the
    /// screen and scrollback (3).
    erase_display(what: u8) => "\x1b[{what}J";
    /// Erases to the end of the line (0), to its start (1), or all of it (2).
    erase_line(what: u8) => "\x1b[{what}K";
    /// Erases the screen and moves the cursor to the top left.
    clear_screen() => "\x1b[2J\x1b[1;1H";
    /// Blanks `n` characters from the cursor on, moving nothing.
    erase_chars(n: u16) => "\x1b[{n}X";
    /// Inserts `n` blank lines at the cursor, pushing lines down.
    insert_lines(n: u16) => "\x1b[{n}L";
    /// Deletes `n` lines from the cursor on, pulling lines up.
    delete_lines(n: u16) => "\x1b[{n}M";
    /// Scrolls the content up `n` rows.
    scroll_up(n: u16) => "\x1b[{n}S";
    /// Scrolls the content down `n` rows.
    scroll_down(n: u16) => "\x1b[{n}T";
    /// Limits scrolling to rows `top` through `bottom` (DECSTBM).
    set_scroll_region(top: u16, bottom: u16) => "\x1b[{top};{bottom}r";
    /// Lets the whole screen scroll again.
    reset_scroll_region() => "\x1b[r";

    /// Resets every color and attribute.
    reset() => "\x1b[0m";
    /// Bold. Turning it off also turns off dim.
    bold(on: bool) => "\x1b[{}m", if on { 1 } else { 22 };
    /// Dim. Turning it off also turns off bold.
    dim(on: bool) => "\x1b[{}m", if on { 2 } else { 22 };
    /// Italic.
    italic(on: bool) => "\x1b[{}m", if on { 3 } else { 23 };
    /// Underline.
    underline(on: bool) => "\x1b[{}m", if on { 4 } else { 24 };
    /// Blink.
    blink(on: bool) => "\x1b[{}m", if on { 5 } else { 25 };
    /// Swaps foreground and background.
    reverse(on: bool) => "\x1b[{}m", if on { 7 } else { 27 };
    /// Hidden text.
    hidden(on: bool) => "\x1b[{}m", if on { 8 } else { 28 };
    /// Strikethrough.
    strike(on: bool) => "\x1b[{}m", if on { 9 } else { 29 };
    /// Foreground from the terminal's palette: 0-7 normal, 8-15 bright.
    fg_color(c: u8) => "\x1b[{}m", if c < 8 { 30 + c as u16 } else { 82 + c as u16 };
    /// Background from the terminal's palette: 0-7 normal, 8-15 bright.
    bg_color(c: u8) => "\x1b[{}m", if c < 8 { 40 + c as u16 } else { 92 + c as u16 };
    /// Foreground from the 256-color palette.
    fg_256(n: u8) => "\x1b[38;5;{n}m";
    /// Background from the 256-color palette.
    bg_256(n: u8) => "\x1b[48;5;{n}m";
    /// Foreground in RGB.
    fg_true_color(r: u8, g: u8, b: u8) => "\x1b[38;2;{r};{g};{b}m";
    /// Background in RGB.
    bg_true_color(r: u8, g: u8, b: u8) => "\x1b[48;2;{r};{g};{b}m";

    /// Shows or hides the cursor.
    cursor_visible(on: bool) => "{}", private_mode(25, on);
    /// Enters or leaves the alternate screen. Leaving also restores the
    /// cursor saved on entry.
    alt_screen(on: bool) => "{}", private_mode(1049, on);
    /// Reports presses, releases, the wheel and drags, in SGR format.
    mouse_tracking(on: bool) => "{}{}{}",
        private_mode(1000, on), private_mode(1002, on), private_mode(1006, on);
    /// Makes an SGR-reporting terminal send mouse positions in pixels. The
    /// reports look the same either way. Turning it off can leave no
    /// extended reporting at all, so `mouse_tracking(true)` has to follow if
    /// tracking should go on.
    mouse_pixels(on: bool) => "{}", private_mode(1016, on);
    /// Marks pasted text, so it can be told from typing.
    bracketed_paste(on: bool) => "{}", private_mode(2004, on);
    /// Reports focus gained and lost.
    focus_reporting(on: bool) => "{}", private_mode(1004, on);
    /// Holds output back until turned off again, to show it all at once.
    synchronized_output(on: bool) => "{}", private_mode(2026, on);
    /// Sets or resets a DEC private mode.
    private_mode(mode: u16, on: bool) => "\x1b[?{mode}{}", if on { 'h' } else { 'l' };

    /// Asks where the cursor is.
    query_cursor_position() => "\x1b[6n";
    /// Asks for the primary device attributes. Nearly every terminal
    /// answers.
    query_device_attributes() => "\x1b[c";
    /// Asks for the secondary device attributes.
    query_secondary_da() => "\x1b[>c";
    /// Asks about a DEC private mode (DECRQM).
    query_mode(mode: u16) => "\x1b[?{mode}$p";
    /// Asks for the foreground color.
    query_fg_color() => "{}", osc(10, "?");
    /// Asks for the background color.
    query_bg_color() => "{}", osc(11, "?");
}

/// Sets the window title and icon name.
pub fn set_title(title: &str) -> impl Display {
    osc(0, title)
}

/// Sets the icon name.
pub fn set_icon_name(name: &str) -> impl Display {
    osc(1, name)
}

/// An operating system command.
///
/// Control characters are removed from `text`. Otherwise text from an
/// untrusted source could end the command early and have the rest of it
/// taken for sequences of its own.
pub fn osc(command: u16, text: &str) -> impl Display {
    Seq(move |f: &mut Formatter<'_>| {
        write!(f, "\x1b]{command};")?;
        text.chars()
            .filter(|c| !c.is_control())
            .try_for_each(|c| f.write_char(c))?;
        f.write_char('\x07')
    })
}
