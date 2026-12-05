package main

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"sync"
	"time"
)

const upstream = "https://github.com/zhaarey/apple-music-downloader"

var releaseTag = regexp.MustCompile(`^v[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}$`)

func version(tag string) [3]int64 {
	if !releaseTag.MatchString(tag) {
		return [3]int64{-1, -1, -1}
	}
	parts := strings.Split(tag[1:], ".")
	return [3]int64{id(parts[0]), id(parts[1]), id(parts[2])}
}
func newer(a, b string) bool {
	av, bv := version(a), version(b)
	for i := range av {
		if av[i] != bv[i] {
			return av[i] > bv[i]
		}
	}
	return false
}
func latestRelease() (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	req, _ := http.NewRequestWithContext(ctx, http.MethodHead, upstream+"/releases/latest", nil)
	client := &http.Client{CheckRedirect: func(_ *http.Request, _ []*http.Request) error { return http.ErrUseLastResponse }}
	r, e := client.Do(req)
	if e != nil {
		return "", e
	}
	defer r.Body.Close()
	u, e := r.Location()
	if e != nil || r.StatusCode < 300 || r.StatusCode >= 400 {
		return "", fmt.Errorf("unexpected release status %d", r.StatusCode)
	}
	tag, ok := strings.CutPrefix(u.Path, "/zhaarey/apple-music-downloader/releases/tag/")
	if u.Scheme != "https" || u.Host != "github.com" || !ok || !releaseTag.MatchString(tag) {
		return "", fmt.Errorf("not an official stable release")
	}
	return tag, nil
}

type engineUpdate struct {
	app, root, toolchain                         string
	mu                                           sync.Mutex
	phase, message, latest, current, currentPath string
	check                                        func() (string, error)
}

func newEngineUpdate(app, state string) *engineUpdate {
	tool := os.Getenv("AMDL_GO")
	if tool == "" {
		tool, _ = exec.LookPath("go")
		if tool == "" {
			home, _ := os.UserHomeDir()
			tool = filepath.Join(home, ".gvm/gos/go1.23.1/bin/go")
		}
	}
	return &engineUpdate{app: app, root: filepath.Join(state, "engine"), toolchain: tool, phase: "idle", check: latestRelease}
}
func (u *engineUpdate) bundle() string {
	if runtime.GOOS == "windows" {
		if data, err := os.ReadFile(filepath.Join(u.root, "current.txt")); err == nil {
			name := strings.TrimSpace(string(data))
			if filepath.IsLocal(name) && filepath.Base(name) == name {
				p := filepath.Join(u.root, name)
				if executable(executablePath(p, "amdl")) && executable(executablePath(p, "amdl-catalog")) {
					return p
				}
			}
		}
	}
	if p, e := filepath.EvalSymlinks(filepath.Join(u.root, "current")); e == nil && filepath.Dir(p) == u.root {
		if executable(executablePath(p, "amdl")) && executable(executablePath(p, "amdl-catalog")) {
			return p
		}
	}
	return binaryDirectory(u.app)
}
func (u *engineUpdate) ready() bool {
	return executable(executablePath(u.bundle(), "amdl"))
}
func command(dir string, d time.Duration, env []string, name string, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), d)
	defer cancel()
	cmd := exec.CommandContext(ctx, name, args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), env...)
	configureChild(cmd)
	cmd.WaitDelay = 5 * time.Second
	raw, e := cmd.Output()
	return strings.TrimSpace(string(raw)), e
}
func (u *engineUpdate) refreshLocked() {
	p := executablePath(u.bundle(), "amdl")
	if p == u.currentPath {
		return
	}
	out, e := command(u.app, 4*time.Second, nil, p, "--version")
	words := strings.Fields(out)
	u.currentPath, u.current = p, ""
	if e == nil && len(words) > 1 && words[0] == "amdl" {
		u.current = words[1]
	}
}
func (u *engineUpdate) reportLocked() object {
	u.refreshLocked()
	return object{"current": u.current, "latest": u.latest, "phase": u.phase, "message": u.message, "available": u.current != "" && newer(u.latest, u.current)}
}
func (u *engineUpdate) snapshot() object { u.mu.Lock(); defer u.mu.Unlock(); return u.reportLocked() }
func (u *engineUpdate) start(action, tag string) (object, error) {
	if action != "check" && action != "install" {
		return nil, bad("未知的更新操作。")
	}
	u.mu.Lock()
	defer u.mu.Unlock()
	report := u.reportLocked()
	if u.phase == "checking" || u.phase == "installing" {
		return report, nil
	}
	if action == "install" && (tag != u.latest || !report["available"].(bool)) {
		return nil, bad("请先检查更新并选择当前可用的版本。")
	}
	u.phase, u.message = "checking", "正在检查 GitHub 正式版…"
	if action == "check" {
		u.latest = ""
	} else {
		u.phase, u.message = "installing", "正在构建 "+tag+"，当前版本仍可用…"
	}
	go u.work(action, tag)
	return u.reportLocked(), nil
}
func (u *engineUpdate) work(action, tag string) {
	latest, e := u.check()
	phase, message := "done", "已是最新正式版。"
	if e != nil {
		log.Printf("AMDL release check: %v", e)
		phase, message = "error", "无法查询 GitHub 正式版，请稍后重试。"
	} else {
		u.mu.Lock()
		u.latest = latest
		u.refreshLocked()
		current := u.current
		u.mu.Unlock()
		if action == "check" {
			if current == "" {
				phase, message = "error", "未能识别当前 AMDL 版本。"
			}
			if current != "" && newer(latest, current) {
				message = "发现新版本 " + latest + "。"
			}
		} else if latest != tag || !newer(tag, current) {
			phase, message = "error", "可用版本已变化，请重新检查后再更新。"
		} else if e = u.install(tag); e != nil {
			log.Printf("AMDL update %s: %v", tag, e)
			phase, message = "error", "更新失败，当前版本未变更。"
			var user userError
			if errors.As(e, &user) {
				message = user.message
			}
		} else {
			message = "已更新到 " + tag + "，之后启动的任务会使用新版本。"
		}
	}
	u.mu.Lock()
	defer u.mu.Unlock()
	u.phase, u.message = phase, message
}
func (u *engineUpdate) install(tag string) error {
	if !releaseTag.MatchString(tag) {
		return bad("不支持此正式版标签。")
	}
	if e := os.MkdirAll(u.root, 0700); e != nil {
		return e
	}
	stage, e := os.MkdirTemp(u.root, "build-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(stage)
	source := filepath.Join(stage, "src")
	if e = os.Mkdir(source, 0700); e != nil {
		return e
	}
	git := func(d time.Duration, a ...string) (string, error) {
		return command(source, d, []string{"GIT_TERMINAL_PROMPT=0", "GIT_CONFIG_GLOBAL=" + os.DevNull, "GIT_CONFIG_SYSTEM=" + os.DevNull}, "git", a...)
	}
	if _, e = git(10*time.Second, "init", "-q"); e != nil {
		return e
	}
	if _, e = git(100*time.Second, "fetch", "-q", "--depth=1", upstream+".git", "refs/tags/"+tag); e != nil {
		return e
	}
	if _, e = git(20*time.Second, "checkout", "-q", "--detach", "FETCH_HEAD"); e != nil {
		return e
	}
	commit, e := git(10*time.Second, "rev-parse", "--verify", "HEAD")
	if e != nil || len(commit) != 40 {
		return fmt.Errorf("cannot identify tagged source")
	}
	patch := filepath.Join(u.app, "amdl-track-events.patch")
	if _, e = git(20*time.Second, "apply", patch); e != nil {
		return bad(tag + " 与当前下载进度或覆盖保护补丁不兼容。当前版本未变更。")
	}
	catalog := filepath.Join(source, "cmd", "amdl-web-catalog")
	if e = os.MkdirAll(catalog, 0700); e != nil {
		return e
	}
	for _, name := range []string{"catalog.go", "catalog_plan.go"} {
		data, e := os.ReadFile(filepath.Join(u.app, name))
		if e != nil {
			return e
		}
		if e = os.WriteFile(filepath.Join(catalog, name), data, 0600); e != nil {
			return e
		}
	}
	output := filepath.Join(stage, "bundle")
	if e = os.Mkdir(output, 0700); e != nil {
		return e
	}
	build := func(a ...string) error {
		args := append([]string{"build", "-mod=readonly", "-trimpath", "-buildvcs=false"}, a...)
		_, e := command(source, 10*time.Minute, []string{"CGO_ENABLED=0", "GOTOOLCHAIN=local", "GOWORK=off", "GOFLAGS="}, u.toolchain, args...)
		if e != nil {
			var exit *exec.ExitError
			if errors.As(e, &exit) {
				log.Printf("AMDL build: %s", tail(string(exit.Stderr), 1800))
			}
		}
		return e
	}
	if e = build("-ldflags", "-X amdl/internal/version.Version="+tag+" -X amdl/internal/version.Commit="+commit, "-o", executablePath(output, "amdl"), "."); e != nil {
		return bad(tag + " 编译未通过，可能需要更新 Go 工具链或适配补丁。当前版本未变更。")
	}
	if e = build("-o", executablePath(output, "amdl-catalog"), "./cmd/amdl-web-catalog"); e != nil {
		return bad(tag + " 的目录查询工具编译未通过。当前版本未变更。")
	}
	id, e := command(source, 8*time.Second, nil, executablePath(output, "amdl"), "--version")
	if e != nil || !strings.HasPrefix(id, "amdl "+tag+" ") {
		return bad("候选版本自检失败。当前版本未变更。")
	}
	probe, e := command(source, 8*time.Second, nil, executablePath(output, "amdl-catalog"), "--self-test")
	if e != nil || probe != "amdl-web-catalog ok" {
		return bad("候选目录工具自检失败。当前版本未变更。")
	}
	name := tag + "-" + commit[:12] + "-" + strings.TrimPrefix(filepath.Base(stage), "build-")
	target := filepath.Join(u.root, name)
	if e = os.Rename(output, target); e != nil {
		return e
	}
	// Readers keep the full old path while the symlink changes to the new bundle.
	if runtime.GOOS == "windows" {
		if e = atomicFile(filepath.Join(u.root, "current.txt"), []byte(name+"\n")); e != nil {
			_ = os.RemoveAll(target)
		}
		return e
	}
	link := filepath.Join(stage, "current")
	if e = os.Symlink(name, link); e != nil {
		_ = os.RemoveAll(target)
		return e
	}
	if e = os.Rename(link, filepath.Join(u.root, "current")); e != nil {
		_ = os.RemoveAll(target)
		return e
	}
	return nil
}
