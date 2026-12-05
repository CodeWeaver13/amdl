package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
)

type userdataPreference struct {
	Active  string `json:"directory,omitempty"`
	Pending string `json:"pending,omitempty"`
}

func (s *server) userPreference() (userdataPreference, error) {
	var p userdataPreference
	b, e := os.ReadFile(s.userdataFile)
	if errors.Is(e, os.ErrNotExist) {
		return p, nil
	}
	if e != nil {
		return p, e
	}
	return p, json.Unmarshal(b, &p)
}

func emptyDataFolder(value, original, profile string) (string, error) {
	if !filepath.IsAbs(value) {
		return "", bad("请选择一个本机的绝对路径。")
	}
	target, e := filepath.EvalSymlinks(filepath.Clean(value))
	if e != nil {
		return "", bad("无法访问所选用户数据文件夹。")
	}
	items, e := os.ReadDir(target)
	if e != nil || !localAccess(target, true) {
		return "", bad("用户数据文件夹不存在或不可写。")
	}
	if under(original, target) || under(target, original) || under(target, profile) {
		return "", bad("请选择与现有数据目录分开的文件夹。")
	}
	if len(items) != 0 {
		return "", bad("请选择一个空文件夹，避免覆盖其他文件。")
	}
	return target, nil
}

func copyUserdataFile(source, target string, info os.FileInfo) error {
	if !info.Mode().IsRegular() {
		return fmt.Errorf("unsupported user data file")
	}
	in, e := os.Open(source)
	if e != nil {
		return e
	}
	defer in.Close()
	mode := info.Mode().Perm() & 0700
	out, e := os.OpenFile(target, os.O_WRONLY|os.O_CREATE|os.O_EXCL, mode)
	if e != nil {
		return e
	}
	n, e := io.Copy(out, in)
	if e == nil && n != info.Size() {
		e = errors.New("incomplete user data copy")
	}
	if e == nil {
		e = out.Sync()
	}
	closeErr := out.Close()
	if e == nil {
		e = closeErr
	}
	if e != nil {
		_ = os.Remove(target)
	}
	return e
}

func copyUserdataEntry(source, target string) error {
	info, e := os.Lstat(source)
	if e != nil {
		return e
	}
	if info.Mode()&os.ModeSymlink != 0 {
		v, e := os.Readlink(source)
		if e != nil || !filepath.IsLocal(v) || filepath.Base(v) != v {
			return fmt.Errorf("invalid installed engine pointer")
		}
		return os.Symlink(v, target)
	}
	if !info.IsDir() {
		return copyUserdataFile(source, target, info)
	}
	if e = os.Mkdir(target, 0700); e != nil {
		return e
	}
	entries, e := os.ReadDir(source)
	if e == nil {
		for _, entry := range entries {
			name := entry.Name()
			if name == "go-build" || name == "go-mod" || strings.HasPrefix(name, "build-") {
				continue
			}
			if e = copyUserdataEntry(filepath.Join(source, name), filepath.Join(target, name)); e != nil {
				break
			}
		}
	}
	if e != nil {
		_ = os.RemoveAll(target)
	}
	return e
}

func (s *server) migrateUserdata(target string, p userdataPreference) error {
	srcLock, e := os.OpenFile(filepath.Join(s.state, "web-instance.lock"), os.O_RDWR|os.O_CREATE, 0600)
	if e != nil {
		return e
	}
	defer srcLock.Close()
	if e = lockFile(srcLock); e != nil {
		return e
	}
	// Preserve the records and audition cache. Temporary login disks and rebuildable Go caches are excluded.
	names := []string{"config.yaml", "jobs.sqlite3", "jobs.sqlite3-wal", "jobs.sqlite3-journal", "apple-account", "wrapper-data.img", "engine", "cache", "logs"}
	created := []string{}
	complete := false
	defer func() {
		if !complete {
			for _, name := range created {
				_ = os.RemoveAll(name)
			}
		}
	}()
	for _, name := range names {
		old := filepath.Join(s.state, name)
		if _, e = os.Lstat(old); errors.Is(e, os.ErrNotExist) {
			continue
		} else if e != nil {
			return e
		}
		dest := filepath.Join(target, name)
		if e = copyUserdataEntry(old, dest); e != nil {
			return e
		}
		created = append(created, dest)
	}
	p.Active, p.Pending = target, ""
	if e = atomicFile(s.userdataFile, []byte(encoded(p))); e != nil {
		return e
	}
	s.state = target
	complete = true
	return nil
}

func (s *server) openUserdataProfile() (*os.File, error) {
	if !filepath.IsAbs(s.userdataFile) {
		return nil, errors.New("desktop user data configuration path must be absolute")
	}
	parent := filepath.Dir(s.userdataFile)
	if e := os.MkdirAll(parent, 0700); e != nil {
		return nil, e
	}
	lock, e := os.OpenFile(filepath.Join(parent, "desktop-instance.lock"), os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return nil, e
	}
	if e = lockFile(lock); e != nil {
		lock.Close()
		return nil, fmt.Errorf("desktop app is already using this profile: %w", e)
	}
	p, e := s.userPreference()
	if e != nil {
		lock.Close()
		return nil, e
	}
	if p.Active != "" {
		st, e := os.Stat(p.Active)
		if e != nil || !filepath.IsAbs(p.Active) || !st.IsDir() {
			lock.Close()
			return nil, errors.New("configured desktop user data directory is unavailable")
		}
		s.state = p.Active
	}
	if e = os.MkdirAll(s.state, 0700); e != nil {
		lock.Close()
		return nil, e
	}
	if p.Pending != "" {
		dest, e := emptyDataFolder(p.Pending, s.state, s.userdataFile)
		if e == nil {
			e = s.migrateUserdata(dest, p)
		}
		if e != nil {
			s.userdataNotice = "用户数据未迁移，仍在原文件夹。请重新选择一个可写的空文件夹。"
			p.Pending = ""
			_ = atomicFile(s.userdataFile, []byte(encoded(p)))
		}
		if e == nil {
			s.userdataNotice = "用户数据已迁移。旧文件夹仍保留，可以核对后再清理。"
		}
	}
	return lock, nil
}

func (s *server) setUserdata(value string) (object, error) {
	if len(value) > 4096 || strings.IndexByte(value, 0) >= 0 {
		return nil, bad("用户数据路径无效。")
	}
	dir, e := emptyDataFolder(value, s.state, s.userdataFile)
	if e != nil {
		return nil, e
	}
	s.userdataLock.Lock()
	defer s.userdataLock.Unlock()
	p, e := s.userPreference()
	if e != nil {
		return nil, e
	}
	p.Pending = dir
	if e = atomicFile(s.userdataFile, []byte(encoded(p))); e != nil {
		return nil, e
	}
	return object{"pending": dir}, nil
}

func (s *server) userdataStatus() object {
	p, _ := s.userPreference()
	return object{"directory": s.state, "pending": p.Pending, "notice": s.userdataNotice}
}
