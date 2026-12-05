package main

import (
	"os"
	"os/exec"
	"syscall"
)

func openNativeAudio(p string) (*os.File, error) {
	fd, e := syscall.Open(p, syscall.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK|syscall.O_CLOEXEC, 0)
	if e != nil {
		return nil, e
	}
	return os.NewFile(uintptr(fd), p), nil
}
func inputPath(*os.File) string              { return "/dev/fd/3" }
func audioFileArg(cmd *exec.Cmd, f *os.File) { cmd.ExtraFiles = []*os.File{f} }
