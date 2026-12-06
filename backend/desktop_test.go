package main

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
)

func TestWindowsQEMURemovesOnlyVerbatimDriveAndUNCPrefixes(t *testing.T) {
	for _, tc := range []struct{ in, want string }{
		{`\\?\C:\Users\fixture\AppData\Local\AMDL Studio\amdl-runtime`, `C:\Users\fixture\AppData\Local\AMDL Studio\amdl-runtime`},
		{`\\?\UNC\server\share\AMDL Studio`, `\\server\share\AMDL Studio`},
		{`\\?\d:\AMDL Studio`, `d:\AMDL Studio`},
		{`C:\AMDL Studio`, `C:\AMDL Studio`},
		{`\\?\Volume{example}\AMDL Studio`, `\\?\Volume{example}\AMDL Studio`},
	} {
		if got := windowsQEMUPath(tc.in); got != tc.want {
			t.Errorf("windowsQEMUPath(%q) = %q, want %q", tc.in, got, tc.want)
		}
	}
}

func TestWindowsQEMUCommandNormalizesDefaultInstallerPaths(t *testing.T) {
	if runtime.GOOS != "windows" {
		t.Skip("tests Windows filepath and exec behavior")
	}
	t.Setenv("AMDL_QEMU", "")
	app := filepath.Join(t.TempDir(), "AppData", "Local", "AMDL Studio", "amdl-runtime")
	qemu := filepath.Join(app, "wrapper", "qemu")
	share := filepath.Join(qemu, "share")
	if err := os.MkdirAll(share, 0700); err != nil {
		t.Fatal(err)
	}
	program := filepath.Join(qemu, "qemu-system-x86_64.exe")
	if err := os.WriteFile(program, []byte("fixture executable"), 0600); err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	desktop := desktopWrapper{app: "\\\\?\\" + app, state: dir, hostPort: "43210"}
	for _, mode := range []string{"serve", "login"} {
		cmd, err := desktop.command(dir, mode)
		if err != nil {
			t.Fatal(err)
		}
		if cmd.Path != program || cmd.Args[0] != program || cmd.Dir != dir {
			t.Fatalf("%s: command = %q, working dir = %q", mode, cmd.Args, cmd.Dir)
		}
		want := map[string]string{
			"-kernel": filepath.Join(app, "wrapper", "vmlinuz"),
			"-initrd": filepath.Join(app, "wrapper", "wrapper-initramfs.cpio.gz"),
			"-L":      share,
		}
		for i, flag := range cmd.Args[:len(cmd.Args)-1] {
			if value, ok := want[flag]; ok {
				if cmd.Args[i+1] != value {
					t.Errorf("%s %s = %q, want %q", mode, flag, cmd.Args[i+1], value)
				}
				delete(want, flag)
			}
		}
		if len(want) != 0 {
			t.Fatalf("%s: missing QEMU arguments %v", mode, want)
		}
	}
}

type pacedInputProbe struct{ bytes.Buffer }

func (p *pacedInputProbe) Write(data []byte) (int, error) {
	if len(data) != 1 {
		panic("Windows guest serial input was sent as a burst")
	}
	return p.Buffer.Write(data)
}

func TestWindowsGuestInputKeepsEveryByte(t *testing.T) {
	var pipe pacedInputProbe
	for _, value := range []string{"fixture@example.invalid", "synthetic-密码#264", "612345"} {
		if err := sendLoginInput(context.Background(), &pipe, value, time.Nanosecond); err != nil {
			t.Fatal(err)
		}
	}
	if got := pipe.String(); got != "fixture@example.invalid\nsynthetic-密码#264\n612345\n" {
		t.Fatalf("incorrect guest console input: %q", got)
	}
}

func TestFailedLoginDoesNotAssumeAppleRejectedCredentials(t *testing.T) {
	if got := failedLoginPrompt(false, false, false, false); !strings.Contains(got, "读取账号前") {
		t.Fatal(got)
	}
	if got := failedLoginPrompt(true, true, false, false); !strings.Contains(got, "没有收到 Apple 二次验证请求") {
		t.Fatal(got)
	}
	if got := failedLoginPrompt(true, true, false, true); !strings.Contains(got, "Apple 未通过账号验证") {
		t.Fatal(got)
	}
}

func TestDesktopUsesOnlySelectedFolder(t *testing.T) {
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	s := &server{db: db, desktop: true, mountSource: "//example.invalid/downloads", wake: make(chan struct{}, 1)}
	if err = s.initialize(); err != nil {
		t.Fatal(err)
	}
	if dir, _, err := s.defaults(db); err != nil || dir != "" {
		t.Fatalf("unexpected default directory %q: %v", dir, err)
	}
	if s.storage("", true) {
		t.Fatal("working directory silently accepted")
	}
	if _, err := s.prepare(context.Background(), nil, ""); err == nil {
		t.Fatal("queue must require a selected directory")
	}
	dir := filepath.Join(t.TempDir(), "本地 音乐")
	if err = os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	want, err := filepath.EvalSymlinks(dir)
	if err != nil {
		t.Fatal(err)
	}
	selected, err := s.saveDirectory(dir)
	if err != nil || selected != want {
		t.Fatalf("%q, %v", selected, err)
	}
	p, err := s.prepare(context.Background(), nil, "")
	if err != nil || p.directory != want {
		t.Fatalf("%+v, %v", p, err)
	}
	if err = os.RemoveAll(dir); err != nil {
		t.Fatal(err)
	}
	if s.storage(want, true) {
		t.Fatal("removed directory still marked writable")
	}
}

func TestDesktopDownloadFolderUsesJobDirectory(t *testing.T) {
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	s := &server{db: db, desktop: true}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	current := t.TempDir()
	old := filepath.Join(t.TempDir(), "旧 下载目录")
	if err := os.Mkdir(old, 0700); err != nil {
		t.Fatal(err)
	}
	if err := setSetting(db, "download_directory", current); err != nil {
		t.Fatal(err)
	}
	if _, err := db.Exec("INSERT INTO jobs(id,url,format,created,state,directory) VALUES(1,?,'alac',1,'completed',?)", "https://music.apple.com/cn/album/111", old); err != nil {
		t.Fatal(err)
	}
	if got, err := s.downloadFolder(nil); got != current || err != nil {
		t.Fatalf("default = %q, %v", got, err)
	}
	input := input{"job": json.RawMessage("1")}
	if got, err := s.downloadFolder(input); got != old || err != nil {
		t.Fatalf("job = %q, %v", got, err)
	}
	if err := os.Remove(old); err != nil {
		t.Fatal(err)
	}
	if got, err := s.downloadFolder(input); got != "" || err == nil {
		t.Fatalf("removed folder must fail without using the current directory: %q, %v", got, err)
	}
}
func TestDesktopBootstrapCookie(t *testing.T) {
	root := t.TempDir()
	if err := os.Mkdir(filepath.Join(root, "static"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "static", "index.html"), []byte("desktop started"), 0600); err != nil {
		t.Fatal(err)
	}
	s := &server{app: root, desktop: true, desktopKey: strings.Repeat("a", 64)}
	call := func(path string, cookie *http.Cookie) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "http://127.0.0.1:32123"+path, nil)
		if cookie != nil {
			r.AddCookie(cookie)
		}
		w := httptest.NewRecorder()
		s.serve(w, r, true)
		return w
	}
	if got := call("/", nil); got.Code != 403 {
		t.Fatal(got.Code)
	}
	start := call("/desktop/start?key="+s.desktopKey, nil)
	if start.Code != 303 || start.Header().Get("Location") != "/" {
		t.Fatal(start.Code, start.Header())
	}
	cookie := start.Result().Cookies()
	if len(cookie) != 1 || !cookie[0].HttpOnly || cookie[0].SameSite != http.SameSiteStrictMode {
		t.Fatal("session cookie not scoped safely")
	}
	w := call("/", cookie[0])
	if w.Code != 200 || w.Body.String() != "desktop started" {
		t.Fatal(w.Code, w.Body)
	}
}
