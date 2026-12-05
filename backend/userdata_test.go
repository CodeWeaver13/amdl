package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestDesktopUserdataMovesRecordsAndAuditionCache(t *testing.T) {
	home := t.TempDir()
	original := filepath.Join(home, "original")
	target := filepath.Join(home, "new user data")
	profile := filepath.Join(home, "profile", "userdata.json")
	for _, dir := range []string{original, target, filepath.Join(original, "cache", "playback-cache"), filepath.Join(original, "cache", "go-build"), desktopLogPath(original)} {
		if e := os.MkdirAll(dir, 0700); e != nil {
			t.Fatal(e)
		}
	}
	samples := map[string]string{"jobs.sqlite3": "test database", "config.yaml": "test config", "wrapper-data.img": "dummy wrapper state",
		"apple-account": "example invalid account", "cache/playback-cache/track.mp3": "mock preview", "logs/amdl-studio.log": "fake runtime event"}
	for name, data := range samples {
		if e := os.WriteFile(filepath.Join(original, name), []byte(data), 0600); e != nil {
			t.Fatal(e)
		}
	}
	if e := os.WriteFile(filepath.Join(original, "cache/go-build/compiler-cache"), []byte("temporary"), 0600); e != nil {
		t.Fatal(e)
	}
	s := &server{state: original, desktop: true, userdataFile: profile}
	lock, e := s.openUserdataProfile()
	if e != nil {
		t.Fatal(e)
	}
	if _, e := s.setUserdata(target); e != nil {
		lock.Close()
		t.Fatal(e)
	}
	if s.state != original {
		t.Fatal("mutated the active data directory without restarting")
	}
	if e = lock.Close(); e != nil {
		t.Fatal(e)
	}
	next := &server{state: original, desktop: true, userdataFile: profile}
	lock, e = next.openUserdataProfile()
	if e != nil {
		t.Fatal(e)
	}
	defer lock.Close()
	real, e := filepath.EvalSymlinks(target)
	if e != nil || next.state != real {
		t.Fatalf("%q, %v", next.state, e)
	}
	for name, data := range samples {
		for _, dir := range []string{original, next.state} {
			got, e := os.ReadFile(filepath.Join(dir, name))
			if e != nil || string(got) != data {
				t.Fatalf("%s: %s %v", name, got, e)
			}
		}
	}
	if _, e = os.Stat(filepath.Join(next.state, "cache", "go-build")); !os.IsNotExist(e) {
		t.Fatal("copied a build cache")
	}
	pref, e := next.userPreference()
	if e != nil || pref.Pending != "" || pref.Active != real {
		t.Fatalf("%+v %v", pref, e)
	}
	if _, e = next.setUserdata(original); e == nil {
		t.Fatal("accepted a non-empty destination")
	}
}
