package main

import (
	"os"
	"os/exec"
	"strconv"
	"syscall"
)

func openAudio(root, p string) (*os.File, os.FileInfo, error) {
	fd, e := syscall.Open(p, syscall.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK|syscall.O_CLOEXEC, 0)
	if e != nil {
		return nil, nil, e
	}
	f := os.NewFile(uintptr(fd), p)
	st, e := f.Stat()
	real, e2 := os.Readlink("/proc/self/fd/" + strconv.Itoa(fd))
	if e != nil || e2 != nil || real != p || !under(root, real) || !st.Mode().IsRegular() || st.Size() == 0 {
		f.Close()
		return nil, nil, os.ErrNotExist
	}
	return f, st, nil
}
func inputPath(*os.File) string              { return "/proc/self/fd/3" }
func audioFileArg(cmd *exec.Cmd, f *os.File) { cmd.ExtraFiles = []*os.File{f} }
