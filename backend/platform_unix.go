//go:build linux || darwin

package main

import (
	"errors"
	"os"
	"os/exec"
	"syscall"
)

func privateUmask()             { syscall.Umask(0077) }
func lockFile(f *os.File) error { return syscall.Flock(int(f.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) }
func configureChild(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if cmd.Cancel != nil {
		cmd.Cancel = func() error { return killChild(cmd) }
	}
}
func killChild(cmd *exec.Cmd) error {
	e := syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
	if errors.Is(e, syscall.ESRCH) {
		return os.ErrProcessDone
	}
	return e
}
func executable(path string) bool {
	st, e := os.Stat(path)
	return e == nil && st.Mode().IsRegular() && syscall.Access(path, 1) == nil
}
func localAccess(path string, write bool) bool {
	mode := uint32(5)
	if write {
		mode = 3
	}
	return syscall.Access(path, mode) == nil
}
func fileIdentity(_ string, st os.FileInfo) (uint64, uint64, bool) {
	raw, ok := st.Sys().(*syscall.Stat_t)
	if !ok {
		return 0, 0, false
	}
	return uint64(raw.Dev), raw.Ino, true
}
