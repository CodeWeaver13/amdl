package main

import (
	"os"
	"regexp"
	"strconv"
	"strings"
	"syscall"
)

var mountEscape = regexp.MustCompile(`\\([0-7]{3})`)

func unescapeMount(v string) string {
	return mountEscape.ReplaceAllStringFunc(v, func(m string) string { n, _ := strconv.ParseInt(m[1:], 8, 8); return string(byte(n)) })
}
func (s *server) linuxStorage(dir string, write bool) bool {
	mode := uint32(5)
	if write {
		mode = 3
	}
	if syscall.Access(dir, mode) != nil {
		return false
	}
	fd, e := syscall.Open(dir, syscall.O_RDONLY|syscall.O_DIRECTORY|syscall.O_NOFOLLOW|syscall.O_CLOEXEC, 0)
	if e != nil {
		return false
	}
	defer syscall.Close(fd)
	if s.mountSource == "" || !under(s.music, dir) {
		return true
	}
	info, e := os.ReadFile("/proc/self/fdinfo/" + strconv.Itoa(fd))
	if e != nil {
		return false
	}
	var mount string
	for _, line := range strings.Split(string(info), "\n") {
		if val, ok := strings.CutPrefix(line, "mnt_id:"); ok {
			mount = strings.TrimSpace(val)
			break
		}
	}
	if mount == "" {
		return false
	}
	info, e = os.ReadFile("/proc/self/mountinfo")
	if e != nil {
		return false
	}
	for _, line := range strings.Split(string(info), "\n") {
		if !strings.HasPrefix(line, mount+" ") {
			continue
		}
		l, r, ok := strings.Cut(line, " - ")
		if !ok {
			return false
		}
		a, b := strings.Fields(l), strings.Fields(r)
		if len(a) < 5 || len(b) < 2 {
			return false
		}
		source, root := unescapeMount(b[1]), unescapeMount(a[3])
		return (b[0] == "cifs" || b[0] == "smb3") && unescapeMount(a[4]) == s.music &&
			((source == s.mountSource && root == s.mountRoot) || source == strings.TrimRight(s.mountSource, "/")+s.mountRoot)
	}
	return false
}
