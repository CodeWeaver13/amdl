package main

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	_ "modernc.org/sqlite"
)

type object = map[string]any
type input = map[string]json.RawMessage
type userError struct {
	status  int
	message string
}

func (e userError) Error() string           { return e.message }
func bad(message string) error              { return userError{400, message} }
func conflict(message string) error         { return userError{409, message} }
func missing(message string) error          { return userError{404, message} }
func read[T any](m input, key string) (v T) { _ = json.Unmarshal(m[key], &v); return }
func encoded(v any) string                  { b, _ := json.Marshal(v); return string(b) }
func fallback(s, other string) string {
	if s == "" {
		return other
	}
	return s
}
func env(key, def string) string {
	if v, ok := os.LookupEnv(key); ok {
		return v
	}
	return def
}

type server struct {
	app, state, music, mountSource, mountRoot, lan, client, port, wrapperURL string
	db                                                                       *sql.DB
	engine                                                                   *engineUpdate
	wrapper                                                                  *wrapperService
	login                                                                    *webLogin
	audio                                                                    *audioService
	device                                                                   chan struct{}
	switchLock                                                               sync.Mutex
	switching                                                                bool
	wake                                                                     chan struct{}
	offers                                                                   offerStore
	desktop                                                                  bool
	desktopKey                                                               string
	userdataFile, userdataNotice                                             string
	userdataLock                                                             sync.Mutex
}

func executablePath(dir, name string) string {
	if runtime.GOOS == "windows" {
		name += ".exe"
	}
	return filepath.Join(dir, name)
}

func appBinary(app, name string) string {
	return executablePath(binaryDirectory(app), name)
}

func binaryDirectory(app string) string { return env("AMDL_BIN_DIR", filepath.Join(app, "bin")) }

func main() {
	if len(os.Args) == 2 && os.Args[1] == "--health" {
		resp, err := wrapperHTTP.Get("http://127.0.0.1:" + env("AMDL_PORT", "8787") + "/api/status")
		if err != nil {
			os.Exit(1)
		}
		defer resp.Body.Close()
		var result struct{ Wrapper, Engine bool }
		if resp.StatusCode != 200 || json.NewDecoder(io.LimitReader(resp.Body, 8192)).Decode(&result) != nil || !result.Wrapper || !result.Engine {
			os.Exit(1)
		}
		return
	}
	privateUmask()
	home, _ := os.UserHomeDir()
	self, err := os.Executable()
	if err != nil {
		log.Fatal(err)
	}
	s := &server{
		app: env("AMDL_APP", filepath.Dir(filepath.Dir(self))), state: env("AMDL_STATE", filepath.Join(home, ".local/state/amdl-web")), music: env("AMDL_MUSIC", filepath.Join(home, "Music")),
		mountSource: os.Getenv("AMDL_MOUNT_SOURCE"), mountRoot: env("AMDL_MOUNT_ROOT", "/AMDL"),
		lan: os.Getenv("AMDL_LAN_ADDRESS"), client: os.Getenv("AMDL_LAN_CLIENT"), port: env("AMDL_PORT", "8787"),
		wrapperURL: "http://127.0.0.1:" + env("AMDL_WRAPPER_PORT", "12340"), device: make(chan struct{}, 1), wake: make(chan struct{}, 1),
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if os.Getenv("AMDL_DESKTOP") == "1" {
		s.desktop, s.desktopKey = true, os.Getenv("AMDL_DESKTOP_KEY")
		if !desktopKeyPattern.MatchString(s.desktopKey) || os.Getenv("AMDL_STATE") == "" {
			log.Fatal("desktop app state and session key are required")
		}
		s.userdataFile = env("AMDL_USERDATA_FILE", filepath.Join(filepath.Dir(s.state), "userdata.json"))
		s.lan, s.client, s.mountSource, s.music, s.port = "", "", "", "", "0"
		ln, e := net.Listen("tcp4", "127.0.0.1:0")
		if e != nil {
			log.Fatal(e)
		}
		s.wrapperURL = "http://" + ln.Addr().String()
		_ = ln.Close()
		// The desktop launcher owns this pipe. Closing it stops queued work and QEMU.
		go func() { _, _ = io.Copy(io.Discard, os.Stdin); stop() }()
	}
	if err := s.run(ctx); err != nil {
		log.Fatal(err)
	}
}

func (s *server) run(ctx context.Context) error {
	if s.desktop {
		profile, e := s.openUserdataProfile()
		if e != nil {
			return e
		}
		defer profile.Close()
		if e = logDesktopToFile(s.state); e != nil {
			log.Printf("could not open user-data log: %v", e)
		}
		log.Printf("AMDL Studio backend starting")
	}
	if err := os.MkdirAll(s.state, 0700); err != nil {
		return err
	}
	lock, err := os.OpenFile(filepath.Join(s.state, "web-instance.lock"), os.O_CREATE|os.O_RDWR, 0600)
	if err != nil {
		return err
	}
	defer lock.Close()
	if err = lockFile(lock); err != nil {
		return fmt.Errorf("state already in use: %w", err)
	}
	dbPath := filepath.ToSlash(filepath.Join(s.state, "jobs.sqlite3"))
	if runtime.GOOS == "windows" && !strings.HasPrefix(dbPath, "/") {
		dbPath = "/" + dbPath
	}
	database, err := sql.Open("sqlite", (&url.URL{Scheme: "file", Path: dbPath, RawQuery: "_pragma=busy_timeout%285000%29&_txlock=immediate"}).String())
	if err != nil {
		return err
	}
	defer database.Close()
	database.SetMaxOpenConns(1)
	s.db = database
	s.engine = newEngineUpdate(s.app, s.state)
	cacheHome := s.state
	if s.desktop {
		cacheHome = filepath.Join(s.state, "cache")
		if err := os.MkdirAll(cacheHome, 0700); err != nil {
			return err
		}
		_ = os.Setenv("GOCACHE", filepath.Join(cacheHome, "go-build"))
		_ = os.Setenv("GOMODCACHE", filepath.Join(cacheHome, "go-mod"))
	}
	s.audio = newAudioService(s.app, cacheHome)
	s.wrapper = newWrapperService(s.app, os.Getenv("AMDL_MANAGE_WRAPPER") == "1")
	if s.desktop {
		s.wrapper.managed = true
		s.wrapper.desktop = &desktopWrapper{app: s.app, state: s.state, hostPort: strings.TrimPrefix(s.wrapperURL, "http://127.0.0.1:")}
	}
	s.login = &webLogin{server: s, phase: "idle"}
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	s.login.parent = ctx
	addresses := []string{"127.0.0.1"}
	if s.lan != "" && s.client != "" {
		addresses = append(addresses, s.lan)
	}
	type listener struct {
		net.Listener
		local bool
	}
	listeners := []listener{}
	for i, addr := range addresses {
		l, e := net.Listen("tcp4", net.JoinHostPort(addr, s.port))
		if e != nil {
			return e
		}
		defer l.Close()
		listeners = append(listeners, listener{l, i == 0})
	}
	if err = s.initialize(); err != nil {
		return err
	}
	if s.wrapper.managed {
		if err := s.bootstrapWrapper(); err != nil {
			return err
		}
		if err := s.wrapper.control("start"); err != nil {
			return err
		}
		defer s.wrapper.close()
		go s.wrapper.watch(ctx, func() bool {
			online, _ := s.wrapperStatus()
			return online
		}, s.device)
	}
	defer s.login.shutdown()
	finished := make(chan struct{})
	go func() { defer close(finished); s.worker(ctx) }()
	defer func() { stop(); <-finished }()
	failures := make(chan error, len(listeners))
	for _, l := range listeners {
		h := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { s.serve(w, r, l.local) }), ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 12 * time.Second, IdleTimeout: 40 * time.Second, MaxHeaderBytes: 32 << 10}
		defer h.Close()
		go func() { failures <- h.Serve(l) }()
		log.Printf("AMDL web listening on http://%s", l.Addr())
	}
	if s.desktop {
		fmt.Printf("AMDL_DESKTOP_READY http://%s\n", listeners[0].Addr())
	}
	select {
	case <-ctx.Done():
		return nil
	case err := <-failures:
		return err
	}
}

var localHost = regexp.MustCompile(`(?i)^(127\.0\.0\.1|localhost)(:[0-9]{1,5})?$`)
var desktopKeyPattern = regexp.MustCompile(`^[a-f0-9]{64}$`)
var recordRoute = regexp.MustCompile(`^/api/(jobs|history)/manage$`)
var jobRoute = regexp.MustCompile(`^/api/jobs/([1-9][0-9]{0,10})(/cancel)?$`)
var aliasRoute = regexp.MustCompile(`^/api/history/([1-9][0-9]{0,10})/alias$`)
var audioRoute = regexp.MustCompile(`^/api/audio/([1-9][0-9]{0,10})/([0-9]{1,5})$`)
var assets = map[string]string{"/": "index.html", "/app.css": "app.css", "/app.js": "app.js", "/noto-sans-sc.woff2": "noto-sans-sc.woff2", "/noto-sans-sc-text.woff2": "noto-sans-sc-text.woff2"}

func reply(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}
func response(w http.ResponseWriter, v any, err error, status int) {
	if err == nil {
		reply(w, status, v)
		return
	}
	var e userError
	if errors.As(err, &e) {
		reply(w, e.status, object{"error": e.message})
		return
	}
	log.Printf("request failure: %T", err)
	reply(w, 500, object{"error": "服务暂时无法完成操作，请稍后重试。"})
}
func (s *server) serve(w http.ResponseWriter, r *http.Request, local bool) {
	h := w.Header()
	h.Set("Cache-Control", "no-store")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("Content-Security-Policy", "default-src 'self'; img-src 'self' https://*.mzstatic.com; object-src 'none'; frame-ancestors 'none'; base-uri 'none'")
	peer, _, _ := net.SplitHostPort(r.RemoteAddr)
	if !(local && localHost.MatchString(r.Host)) && !(s.lan != "" && s.client != "" && r.Host == net.JoinHostPort(s.lan, s.port) && (peer == s.lan || peer == s.client)) {
		reply(w, 403, object{"error": "请使用已授权的内网地址访问。"})
		return
	}
	if s.desktop {
		if r.Method == http.MethodGet && r.URL.Path == "/desktop/start" &&
			subtle.ConstantTimeCompare([]byte(r.URL.Query().Get("key")), []byte(s.desktopKey)) == 1 {
			http.SetCookie(w, &http.Cookie{Name: "amdl_desktop_session", Value: s.desktopKey, Path: "/", HttpOnly: true, SameSite: http.SameSiteStrictMode})
			http.Redirect(w, r, "/", http.StatusSeeOther)
			return
		}
		session, e := r.Cookie("amdl_desktop_session")
		if e != nil || subtle.ConstantTimeCompare([]byte(session.Value), []byte(s.desktopKey)) != 1 {
			reply(w, 403, object{"error": "请从 AMDL 桌面应用打开页面。"})
			return
		}
	}
	path := r.URL.Path
	if r.Method == "GET" || r.Method == "HEAD" {
		if m := audioRoute.FindStringSubmatch(path); m != nil {
			i, _ := strconv.Atoi(m[2])
			s.serveAudio(w, r, id(m[1]), i)
			return
		}
		if asset := assets[path]; asset != "" {
			if asset == "noto-sans-sc-text.woff2" {
				h.Set("Cache-Control", "private, max-age=86400")
			}
			http.ServeFile(w, r, filepath.Join(s.app, "static", asset))
			return
		}
		if r.Method == "GET" {
			v, err := s.get(path)
			response(w, v, err, 200)
			return
		}
	}
	if r.Method != "POST" {
		reply(w, 404, object{"error": "页面不存在。"})
		return
	}
	origin := r.Header.Get("Origin")
	needsOrigin := path == "/api/login" || path == "/api/logout" || path == "/api/settings/update" || strings.HasPrefix(path, "/api/desktop/") || recordRoute.MatchString(path)
	if (origin != "" && origin != "http://"+r.Host) || (origin == "" && needsOrigin) {
		reply(w, 403, object{"error": "请求来源无效。"})
		return
	}
	if strings.TrimSpace(strings.SplitN(r.Header.Get("Content-Type"), ";", 2)[0]) != "application/json" {
		reply(w, 415, object{"error": "请使用 JSON 提交。"})
		return
	}
	d := json.NewDecoder(http.MaxBytesReader(w, r.Body, 24000))
	var in input
	if d.Decode(&in) != nil || in == nil || d.Decode(new(any)) != io.EOF {
		reply(w, 400, object{"error": "无法读取提交内容。"})
		return
	}
	v, err, status := s.post(r.Context(), path, in, origin != "")
	response(w, v, err, status)
}
func id(raw string) int64  { v, _ := strconv.ParseInt(raw, 10, 64); return v }
func validID(v int64) bool { return v > 0 && v < 100000000000 }
func (s *server) get(path string) (any, error) {
	switch path {
	case "/api/status":
		return s.status()
	case "/api/login":
		v, _ := os.ReadFile(filepath.Join(s.state, "apple-account"))
		return object{"account": strings.TrimSpace(string(v))}, nil
	case "/api/settings/update":
		return s.engine.snapshot(), nil
	case "/api/jobs":
		return s.listJobs()
	case "/api/history":
		return s.history()
	case "/api/playback":
		return s.playback()
	}
	if m := jobRoute.FindStringSubmatch(path); m != nil && m[2] == "" {
		return s.jobInfo(id(m[1]))
	}
	return nil, missing("页面不存在。")
}
func (s *server) post(ctx context.Context, path string, in input, origin bool) (v any, err error, status int) {
	status = 200
	if m := recordRoute.FindStringSubmatch(path); m != nil {
		v, err = s.manage(m[1], in)
		return
	}
	if m := aliasRoute.FindStringSubmatch(path); m != nil {
		var alias string
		if json.Unmarshal(in["alias"], &alias) != nil || len([]rune(alias)) > 80 || strings.ContainsAny(alias, "\r\n\t\x00") {
			err = bad("别名应为一行文字，最多 80 个字。")
			return
		}
		alias = strings.TrimSpace(alias)
		var n int64
		n, err = changed(s.db.Exec("UPDATE link_history SET alias=? WHERE id=?", alias, id(m[1])))
		if n == 0 && err == nil {
			err = missing("历史链接不存在。")
		}
		v = object{"alias": alias}
		return
	}
	if m := jobRoute.FindStringSubmatch(path); m != nil && m[2] != "" {
		n, e := changed(s.db.Exec("UPDATE jobs SET state='cancelled' WHERE id=? AND state='queued'", id(m[1])))
		if e == nil && n == 0 {
			e = conflict("任务已经开始或不在队列中。")
		}
		return object{"cancelled": true}, e, 200
	}
	switch path {
	case "/api/desktop/pick-folder", "/api/desktop/pick-userdata", "/api/desktop/open-userdata", "/api/desktop/open-logs", "/api/desktop/open-source", "/api/desktop/source-pane", "/api/desktop/open-downloads", "/api/desktop/userdata":
		if !s.desktop {
			return nil, missing("此操作不存在。"), 404
		}
		switch path {
		case "/api/desktop/pick-folder":
			fmt.Println("AMDL_DESKTOP_PICK_FOLDER")
		case "/api/desktop/pick-userdata":
			fmt.Println("AMDL_DESKTOP_PICK_USERDATA")
		case "/api/desktop/open-userdata":
			fmt.Printf("AMDL_DESKTOP_OPEN_USERDATA %s\n", encoded(s.state))
		case "/api/desktop/open-logs":
			dir := desktopLogPath(s.state)
			if err := os.MkdirAll(dir, 0700); err != nil {
				return nil, err, 500
			}
			fmt.Printf("AMDL_DESKTOP_OPEN_USERDATA %s\n", encoded(dir))
		case "/api/desktop/open-source":
			link, err := parseLink(read[string](in, "url"))
			if err != nil {
				return nil, err, 400
			}
			fmt.Printf("AMDL_DESKTOP_OPEN_SOURCE %s\n", encoded(link.URL))
		case "/api/desktop/source-pane":
			if !read[bool](in, "visible") {
				fmt.Println("AMDL_DESKTOP_SOURCE_PANE null")
				break
			}
			bounds := read[[]uint32](in, "bounds")
			if len(bounds) != 4 || bounds[2] == 0 || bounds[3] == 0 ||
				bounds[0] > 16384 || bounds[1] > 16384 || bounds[2] > 16384 || bounds[3] > 16384 {
				return nil, bad("来源页显示区域无效。"), 400
			}
			link, err := parseLink(read[string](in, "url"))
			if err != nil {
				return nil, err, 400
			}
			fmt.Printf("AMDL_DESKTOP_SOURCE_PANE %s\n", encoded(object{"url": link.URL, "bounds": bounds}))
		case "/api/desktop/open-downloads":
			dir, err := s.downloadFolder(in)
			if err != nil {
				return nil, err, 400
			}
			fmt.Printf("AMDL_DESKTOP_OPEN_DOWNLOADS %s\n", encoded(dir))
		case "/api/desktop/userdata":
			result, err := s.setUserdata(read[string](in, "directory"))
			return result, err, 200
		}
		return object{"requested": true}, nil, 202
	case "/api/settings/directory":
		x, e := s.saveDirectory(read[string](in, "directory"))
		return object{"directory": x}, e, 200
	case "/api/settings/format":
		x := read[string](in, "format")
		if !audioFormat(x) {
			return nil, bad("请选择 ALAC、AAC 或 Dolby Atmos。"), 400
		}
		return object{"format": x}, setSetting(s.db, "download_format", x), 200
	case "/api/settings/update":
		v, err = s.engine.start(read[string](in, "action"), read[string](in, "version"))
		return v, err, 202
	case "/api/catalog":
		v, err = s.catalog(ctx, in)
		return
	case "/api/login":
		return s.login.handle(in)
	case "/api/logout":
		if !read[bool](in, "confirm") {
			return nil, bad("请确认退出下载器登录。"), 400
		}
		return object{"signed_in": false}, s.login.logout(), 200
	case "/api/jobs":
		if (in["token"] != nil || in["overwrite"] != nil) && !origin {
			return nil, userError{403, "请求来源无效。"}, 403
		}
		return s.addJobs(ctx, in)
	}
	return nil, missing("此操作不存在。"), 404
}
