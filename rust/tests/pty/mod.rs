use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use leak::Terminal;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

/// A `Terminal` on a new pseudo-terminal, the emulator's end of it, and the
/// path of the terminal's end.
pub fn open() -> (Terminal, File, PathBuf) {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let path = PathBuf::from(OsStr::from_bytes(name.as_bytes()));
    let term = Terminal::from_file(open_tty(&path)).unwrap();
    (term, master.into(), path)
}

pub fn open_tty(path: &PathBuf) -> File {
    let noctty = rustix::fs::OFlags::NOCTTY.bits() as i32;
    File::options()
        .read(true)
        .write(true)
        .custom_flags(noctty)
        .open(path)
        .unwrap()
}
