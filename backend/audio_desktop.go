//go:build darwin || windows

package main

import (
	"os"
	"path/filepath"
)

func openAudio(root, p string) (*os.File, os.FileInfo, error) {
	before, e := os.Lstat(p)
	if e != nil || !before.Mode().IsRegular() || before.Size() == 0 {
		return nil, nil, os.ErrNotExist
	}
	f, e := openNativeAudio(p)
	if e != nil {
		return nil, nil, e
	}
	info, e := f.Stat()
	real, e2 := filepath.EvalSymlinks(p)
	after, e3 := os.Stat(p)
	if e != nil || e2 != nil || e3 != nil || real != p || !under(root, real) || !os.SameFile(info, before) || !os.SameFile(info, after) {
		f.Close()
		return nil, nil, os.ErrNotExist
	}
	return f, info, nil
}
