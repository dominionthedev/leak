//go:build darwin || freebsd || linux

package termios

import (
	"errors"

	"golang.org/x/sys/unix"
)

// ErrFdTooLarge means a descriptor can't be passed to select.
var ErrFdTooLarge = errors.New("termios: file descriptor too large for select")

// WaitReadable blocks until fd or wake is readable (end of file counts)
// and reports whether wake is. It lets a reader blocked on a terminal be
// told to stop, which closing the terminal's descriptor doesn't do.
//
// It uses select because poll and kqueue don't support /dev/tty on macOS.
func WaitReadable(fd, wake int) (woken bool, err error) {
	var set unix.FdSet
	if limit := len(set.Bits) * unix.NFDBITS; fd >= limit || wake >= limit {
		return false, ErrFdTooLarge
	}
	for {
		set.Zero()
		set.Set(fd)
		set.Set(wake)
		_, err := unix.Select(max(fd, wake)+1, &set, nil, nil, nil)
		if err == unix.EINTR {
			continue
		}
		if err != nil {
			return false, err
		}
		return set.IsSet(wake), nil
	}
}
