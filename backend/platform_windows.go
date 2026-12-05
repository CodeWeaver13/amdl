package main

import (
	"os"
	"os/exec"
	"syscall"

	"golang.org/x/sys/windows"
)

func privateUmask() {}
func lockFile(f *os.File) error {
	var ov windows.Overlapped
	return windows.LockFileEx(windows.Handle(f.Fd()), windows.LOCKFILE_EXCLUSIVE_LOCK|windows.LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &ov)
}
func configureChild(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: windows.CREATE_NO_WINDOW}
}
func killChild(cmd *exec.Cmd) error { return cmd.Process.Kill() }
func executable(path string) bool   { st, e := os.Stat(path); return e == nil && st.Mode().IsRegular() }
func localAccess(dir string, write bool) bool {
	// Directory existence and actual read/write permissions are checked separately.
	p, e := windows.UTF16PtrFromString(dir)
	if e != nil {
		return false
	}
	access := uint32(windows.FILE_LIST_DIRECTORY)
	if write {
		// On a directory, these bits mean adding a file or subdirectory.
		access = windows.FILE_WRITE_DATA | windows.FILE_APPEND_DATA
	}
	h, e := windows.CreateFile(p, access, windows.FILE_SHARE_READ|windows.FILE_SHARE_WRITE|windows.FILE_SHARE_DELETE, nil,
		windows.OPEN_EXISTING, windows.FILE_FLAG_BACKUP_SEMANTICS, 0)
	if e != nil {
		return false
	}
	return windows.CloseHandle(h) == nil
}
func fileIdentity(path string, st os.FileInfo) (uint64, uint64, bool) {
	f, e := os.Open(path)
	if e != nil {
		return 0, 0, false
	}
	defer f.Close()
	fresh, e := f.Stat()
	if e != nil || !os.SameFile(st, fresh) {
		return 0, 0, false
	}
	var raw windows.ByHandleFileInformation
	if windows.GetFileInformationByHandle(windows.Handle(f.Fd()), &raw) != nil {
		return 0, 0, false
	}
	return uint64(raw.VolumeSerialNumber), uint64(raw.FileIndexHigh)<<32 | uint64(raw.FileIndexLow), true
}
