package main

import (
	"golang.org/x/sys/windows"
	"os"
	"os/exec"
)

func openNativeAudio(p string) (*os.File, error) {
	name, e := windows.UTF16PtrFromString(p)
	if e != nil {
		return nil, e
	}
	h, e := windows.CreateFile(name, windows.GENERIC_READ, windows.FILE_SHARE_READ, nil, windows.OPEN_EXISTING,
		windows.FILE_FLAG_OPEN_REPARSE_POINT|windows.FILE_FLAG_SEQUENTIAL_SCAN, 0)
	if e != nil {
		return nil, e
	}
	return os.NewFile(uintptr(h), p), nil
}
func inputPath(f *os.File) string      { return f.Name() }
func audioFileArg(*exec.Cmd, *os.File) {}
