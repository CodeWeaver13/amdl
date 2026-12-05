package main

import (
	"context"
	"database/sql"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestExistingDatabaseMigration(t *testing.T) {
	db, e := sql.Open("sqlite", ":memory:")
	if e != nil {
		t.Fatal(e)
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	_, e = db.Exec(`CREATE TABLE jobs(id INTEGER PRIMARY KEY,url TEXT NOT NULL,format TEXT NOT NULL,created INTEGER NOT NULL,state TEXT NOT NULL,log TEXT NOT NULL,message TEXT NOT NULL);
 INSERT INTO jobs VALUES (7,'https://music.apple.com/cn/album/123','alac',100,'completed','','');`)
	if e != nil {
		t.Fatal(e)
	}
	s := &server{db: db, music: "/home/example/Music"}
	if e = s.initialize(); e != nil {
		t.Fatal(e)
	}
	jobs, e := s.listJobs()
	if e != nil || len(jobs) != 1 || jobs[0].ID != 7 || jobs[0].Directory != s.music {
		t.Fatalf("%+v %v", jobs, e)
	}
	history, e := s.history()
	if e != nil || len(history) != 1 || history[0].LastUsed != 100 {
		t.Fatalf("%+v %v", history, e)
	}
	id, e := nextID(db, "jobs")
	if e != nil || id != 8 {
		t.Fatalf("%d %v", id, e)
	}
}
func TestCatalogIdentity(t *testing.T) {
	a := catalogKey("https://music.apple.com/cn/album/測試/123?i=456&utm=test")
	b := catalogKey("https://music.apple.com/cn/song/name/456")
	if a != b || a != "cn:song:456" {
		t.Fatal(a, b)
	}
	if _, e := parseLink("https://music.apple.com.evil/cn/album/123"); e == nil {
		t.Fatal("untrusted catalog link accepted")
	}
}
func TestTrackProgress(t *testing.T) {
	p := &progress{tracks: []track{{ID: "123", Number: 1, State: "queued", Percent: ptr(0)}, {ID: "456", Number: 2, State: "queued", Percent: ptr(0)}}, live: -1}
	p.Write([]byte("AMDL_TRACK {\"kind\":\"start\",\"id\":\"123\",\"number\":"))
	p.Write([]byte("1}\rDownloading... 53%\rDownloading... 20%\r"))
	if p.tracks[0].State != "running" || *p.tracks[0].Percent != 53 || p.tracks[1].State != "queued" {
		t.Fatalf("%+v", p.tracks)
	}
	p.Write([]byte("AMDL_TRACK {\"kind\":\"finish\",\"state\":\"completed\",\"path\":\"Test.m4a\"}\nCompleted: 1/1, Warnings: 0, Errors: 0\n"))
	if *p.tracks[0].Percent != 100 || p.tracks[0].Path != "Test.m4a" || p.summary[0] != 1 {
		t.Fatal(p.tracks, p.summary)
	}
}
func TestOriginAndHost(t *testing.T) {
	s := &server{lan: "192.0.2.8", client: "192.0.2.3", port: "8787"}
	for _, pair := range [][2]string{{"http://127.0.0.1:8787", "https://untrusted.invalid"}, {"http://untrusted.invalid", ""}, {"http://127.0.0.1:8787", ""}} {
		req := httptest.NewRequest(http.MethodPost, pair[0]+"/api/settings/update", strings.NewReader(`{"action":"check"}`))
		if pair[1] != "" {
			req.Header.Set("Origin", pair[1])
		}
		w := httptest.NewRecorder()
		s.serve(w, req, true)
		if w.Code != 403 {
			t.Fatalf("http status: %d", w.Code)
		}
	}
}
func TestLoginPTYUses2FA(t *testing.T) {
	dir := t.TempDir()
	script := filepath.Join(dir, "wrapper-vm.sh")
	data := `printf 'Apple Music 账号: '
IFS= read -r account
printf 'Apple Music 密码: '
IFS= read -r password
printf '2FA code: '
IFS= read -r code
if [ "$account" = 'demo@example.invalid' ] && [ "$password" = 'test-only' ] && [ "$code" = 135246 ]; then
  printf 'Apple Music 登录程序已退出（0）\n'
else
  exit 1
fi`
	if e := os.WriteFile(script, []byte(data), 0700); e != nil {
		t.Fatal(e)
	}
	l := &webLogin{server: &server{wrapper: newWrapperService(dir, true)}, token: "test-token", codes: make(chan string, 1)}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	done := make(chan error, 1)
	go func() { done <- l.interactive(ctx, dir, "demo@example.invalid", "test-only", l.codes) }()
	ticker := time.NewTicker(10 * time.Millisecond)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			t.Fatal(ctx.Err())
		case e := <-done:
			if e != nil {
				t.Fatal(e)
			}
			return
		case <-ticker.C:
			l.mu.Lock()
			phase := l.phase
			l.mu.Unlock()
			if phase == "code" {
				_, e, _ := l.handle(input{"action": []byte(`"code"`), "code": []byte(`"135246"`), "token": []byte(`"test-token"`)})
				if e != nil {
					t.Fatal(e)
				}
			}
		}
	}
}
func TestEngineCheckAndVersionGate(t *testing.T) {
	dir := t.TempDir()
	if e := os.Mkdir(filepath.Join(dir, "bin"), 0700); e != nil {
		t.Fatal(e)
	}
	if e := os.WriteFile(filepath.Join(dir, "bin", "amdl"), []byte("#!/bin/sh\nprintf 'amdl v0.1.4\\n'\n"), 0700); e != nil {
		t.Fatal(e)
	}
	u := newEngineUpdate(dir, t.TempDir())
	u.check = func() (string, error) { return "v0.1.4", nil }
	if _, e := u.start("check", ""); e != nil {
		t.Fatal(e)
	}
	for deadline := time.Now().Add(time.Second); time.Now().Before(deadline); time.Sleep(time.Millisecond) {
		r := u.snapshot()
		if r["phase"] == "done" {
			if r["available"] != false || r["current"] != "v0.1.4" || r["latest"] != "v0.1.4" {
				t.Fatal(r)
			}
			if _, e := u.start("install", "v0.1.4"); e == nil {
				t.Fatal("reinstall of same tag should be refused")
			}
			return
		}
	}
	t.Fatal("release check did not finish")
}

func TestBuildOfficialRelease(t *testing.T) {
	if os.Getenv("AMDL_TEST_RELEASE") != "1" {
		t.Skip("requires GitHub and Go module network access")
	}
	app, err := filepath.Abs("..")
	if err != nil {
		t.Fatal(err)
	}
	state := t.TempDir()
	u := newEngineUpdate(app, state)
	if err := u.install("v0.1.4"); err != nil {
		t.Fatal(err)
	}
	// A new manager selects the persisted bundle instead of the image default.
	u = newEngineUpdate(app, state)
	if u.bundle() == filepath.Join(app, "bin") || u.snapshot()["current"] != "v0.1.4" {
		t.Fatal(u.bundle(), u.snapshot())
	}
}
