package main

import (
	"context"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
	"unicode"
)

type wrapperService struct {
	script         string
	managed        bool
	mu             sync.Mutex
	wanted, closed bool
	child          *exec.Cmd
	done           chan struct{}
	desktop        *desktopWrapper
	qmp            *net.TCPListener
	guestControl   *net.TCPListener
	started        atomic.Int64
	lastHealthy    time.Time
	online         atomic.Bool
}

func newWrapperService(app string, managed bool) *wrapperService {
	return &wrapperService{script: filepath.Join(app, "wrapper-vm.sh"), managed: managed}
}
func (w *wrapperService) control(action string) error {
	if !w.managed {
		ctx, cancel := context.WithTimeout(context.Background(), 22*time.Second)
		defer cancel()
		return exec.CommandContext(ctx, "systemctl", "--user", action, "amdl-wrapper.service").Run()
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	w.wanted = action == "start"
	if w.wanted && w.closed {
		return errors.New("wrapper supervisor stopped")
	}
	if w.wanted {
		return w.startChild()
	}
	return w.stopChild()
}
func (w *wrapperService) startChild() error {
	if w.done != nil {
		select {
		case <-w.done:
			w.closeDesktopChannels()
		default:
			return nil
		}
	}
	cmd := exec.Command("/bin/bash", w.script, "serve")
	if w.desktop != nil {
		if p, _ := w.desktop.qemu(); p == "" {
			log.Printf("wrapper-lite not started: QEMU executable missing")
			return nil
		}
		var err error
		cmd, err = w.desktop.command(w.desktop.state, "serve")
		if err != nil {
			return err
		}
	}
	// The interactive login VM is never sent to the shared logs.
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if w.desktop != nil {
		cmd.Stdout = io.Discard
		cmd.Stderr = log.Writer()
		var err error
		w.guestControl, err = desktopChannel(cmd, "-serial")
		if err != nil {
			return err
		}
		w.qmp, err = desktopChannel(cmd, "-qmp")
		if err != nil {
			w.closeDesktopChannels()
			return err
		}
	}
	if e := cmd.Start(); e != nil {
		w.closeDesktopChannels()
		return e
	}
	done := make(chan struct{})
	w.child, w.done = cmd, done
	w.lastHealthy = time.Now()
	w.started.Store(w.lastHealthy.Unix())
	desktop := w.desktop != nil
	if desktop {
		log.Printf("wrapper-lite VM started, waiting for local service")
	}
	go func() {
		e := cmd.Wait()
		if desktop {
			log.Printf("wrapper-lite VM stopped: %v", e)
		}
		close(done)
	}()
	return nil
}
func (w *wrapperService) closeDesktopChannels() {
	if w.qmp != nil {
		_ = w.qmp.Close()
		w.qmp = nil
	}
	if w.guestControl != nil {
		_ = w.guestControl.Close()
		w.guestControl = nil
	}
}

func (w *wrapperService) stopChild() error {
	if w.qmp != nil {
		defer w.closeDesktopChannels()
		return w.stopDesktopChild()
	}
	if w.done == nil {
		return nil
	}
	select {
	case <-w.done:
		return nil
	default:
	}
	_ = w.child.Process.Signal(syscall.SIGTERM)
	select {
	case <-w.done:
		return nil
	case <-time.After(12 * time.Second):
		_ = w.child.Process.Kill()
		select {
		case <-w.done:
			return nil
		case <-time.After(5 * time.Second):
			return errors.New("wrapper failed to stop")
		}
	}
}
func (w *wrapperService) stopDesktopChild() error {
	select {
	case <-w.done:
		return nil
	default:
	}
	if conn, err := acceptDesktopChannel(w.guestControl); err == nil {
		defer conn.Close()
		_ = conn.SetWriteDeadline(time.Now().Add(time.Second))
		if _, err := io.WriteString(conn, "shutdown\n"); err == nil {
			select {
			case <-w.done:
				log.Print("wrapper-lite guest powered down")
				return nil
			case <-time.After(6 * time.Second):
			}
		}
	}
	log.Print("wrapper-lite guest did not power down; requesting QEMU quit")
	if conn, err := acceptDesktopChannel(w.qmp); err == nil {
		defer conn.Close()
		qmp := json.NewDecoder(conn)
		_ = conn.SetDeadline(time.Now().Add(1500 * time.Millisecond))
		var greeting struct{ QMP json.RawMessage }
		if qmp.Decode(&greeting) == nil && greeting.QMP != nil && qmpCommand(conn, qmp, "qmp_capabilities") == nil {
			_ = conn.SetWriteDeadline(time.Now().Add(time.Second))
			_ = json.NewEncoder(conn).Encode(object{"execute": "quit"})
			select {
			case <-w.done:
				return nil
			case <-time.After(2 * time.Second):
			}
		}
	}
	log.Print("wrapper-lite monitor unavailable; stopping QEMU process")
	_ = w.child.Process.Kill()
	select {
	case <-w.done:
		return nil
	case <-time.After(3 * time.Second):
		return errors.New("wrapper failed to stop")
	}
}

func qmpCommand(conn net.Conn, decoder *json.Decoder, command string) error {
	if err := json.NewEncoder(conn).Encode(object{"execute": command}); err != nil {
		return err
	}
	for {
		var response struct {
			Return json.RawMessage
			Error  json.RawMessage
		}
		if err := decoder.Decode(&response); err != nil {
			return err
		}
		if response.Error != nil {
			return fmt.Errorf("QMP rejected %s", command)
		}
		if response.Return != nil {
			return nil
		}
	}
}

func (w *wrapperService) watch(ctx context.Context, probe func() bool, device chan struct{}) {
	t := time.NewTicker(3 * time.Second)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
			w.mu.Lock()
			if w.wanted && !w.closed {
				if w.desktop != nil && time.Since(time.Unix(w.started.Load(), 0)) > 12*time.Second {
					if probe() {
						w.lastHealthy = time.Now()
					} else if time.Since(w.lastHealthy) > 75*time.Second {
						select {
						case device <- struct{}{}:
							log.Print("wrapper-lite status unavailable for 75s; reconnecting with the existing session disk")
							if err := w.stopChild(); err != nil {
								log.Printf("wrapper stop before reconnect: %v", err)
							}
							<-device
						default:
							// Let downloads and login activation finish.
						}
					}
				}
				if e := w.startChild(); e != nil {
					log.Printf("wrapper restart: %v", e)
				}
			}
			w.mu.Unlock()
		}
	}
}
func (w *wrapperService) close() {
	w.mu.Lock()
	defer w.mu.Unlock()
	w.closed, w.wanted = true, false
	_ = w.stopChild()
}

var wrapperHTTP = &http.Client{Transport: &http.Transport{}, Timeout: 1500 * time.Millisecond}

func (s *server) wrapperStatus() (online bool, regions []string) {
	regions = []string{}
	if s.desktop && s.wrapper != nil {
		defer func() {
			if s.wrapper.online.Swap(online) != online {
				log.Printf("wrapper-lite status endpoint available: %t", online)
			}
		}()
	}
	r, e := wrapperHTTP.Get(s.wrapperURL + "/status")
	if e != nil {
		return false, regions
	}
	defer r.Body.Close()
	result := struct {
		Code *int `json:"code"`
		Data struct {
			Regions []string `json:"regions"`
		} `json:"data"`
	}{}
	if r.StatusCode != 200 || json.NewDecoder(io.LimitReader(r.Body, 8192)).Decode(&result) != nil || result.Code == nil || *result.Code != 0 || result.Data.Regions == nil {
		return false, regions
	}
	for _, r := range result.Data.Regions {
		r = strings.ToLower(r)
		if regionPattern.MatchString(r) {
			regions = append(regions, r)
		}
	}
	return true, regions
}
func (s *server) status() (object, error) {
	dir, format, e := s.defaults(s.db)
	if e != nil {
		return nil, e
	}
	nas := s.storage(s.music, true)
	storage := nas
	if dir != s.music {
		storage = s.storage(dir, true)
	}
	online, regions := s.wrapperStatus()
	out := object{"directory": dir, "default_directory": s.music, "download_format": format, "storage": storage, "nas": nas, "wrapper": online, "regions": regions, "engine": s.engine.ready()}
	if s.desktop {
		out["desktop"] = true
		out["userdata"] = s.userdataStatus()
		out["log_directory"] = desktopLogPath(s.state)
		if p, _ := s.wrapper.desktop.qemu(); p == "" {
			out["wrapper_setup"] = "找不到 QEMU。请安装本平台的 qemu-system-x86_64 后重启应用。"
		} else if !online && s.wrapper.started.Load() != 0 {
			out["wrapper_connecting"] = time.Since(time.Unix(s.wrapper.started.Load(), 0)) < 45*time.Second
		}
	}
	return out, nil
}
func createWrapperDisk(dir string) (string, error) {
	path := filepath.Join(dir, "wrapper-data.img")
	f, e := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if e != nil {
		return "", e
	}
	e = f.Truncate(128 << 20)
	closeErr := f.Close()
	if e != nil {
		return "", e
	}
	if closeErr != nil {
		return "", closeErr
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if e = exec.CommandContext(ctx, "/usr/sbin/mkfs.ext4", "-q", "-F", path).Run(); e != nil {
		return "", e
	}
	return path, nil
}
func atomicFile(path string, content []byte) error {
	f, e := os.CreateTemp(filepath.Dir(path), ".amdl-write-")
	if e != nil {
		return e
	}
	name := f.Name()
	defer os.Remove(name)
	_, e = f.Write(content)
	closeErr := f.Close()
	if e != nil {
		return e
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(name, path)
}
func (s *server) bootstrapWrapper() error {
	config := filepath.Join(s.state, "config.yaml")
	if _, e := os.Stat(config); errors.Is(e, os.ErrNotExist) {
		b, e := os.ReadFile(filepath.Join(s.app, "config.default.yaml"))
		if e != nil {
			return e
		}
		if e = atomicFile(config, b); e != nil {
			return e
		}
	} else if e != nil {
		return e
	}
	target := filepath.Join(s.state, "wrapper-data.img")
	if _, e := os.Stat(target); !errors.Is(e, os.ErrNotExist) {
		return e
	}
	dir, e := os.MkdirTemp(s.state, "bootstrap-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(dir)
	image, e := s.wrapper.createDisk(dir)
	if e != nil {
		return e
	}
	if s.desktop {
		return os.Rename(image, target)
	}
	return os.Link(image, target)
}

func (s *server) applyWrapper(image string, signedIn bool) error {
	s.switchLock.Lock()
	s.switching = true
	s.switchLock.Unlock()
	defer func() { s.switchLock.Lock(); s.switching = false; s.switchLock.Unlock(); s.notify() }()
	if signedIn {
		select {
		case s.device <- struct{}{}:
		case <-time.After(180 * time.Second):
			return conflict("当前有下载正在运行，请等它结束后再切换登录状态。")
		}
	} else {
		select {
		case s.device <- struct{}{}:
		default:
			return conflict("当前有下载正在运行，请等它结束后再切换登录状态。")
		}
	}
	defer func() { <-s.device }()
	lease, e := os.OpenFile(filepath.Join(s.state, "wrapper-operation.lock"), os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lease.Close()
	if e = lockFile(lease); e != nil {
		return conflict("下载器正在维护，未切换登录状态。")
	}
	target := filepath.Join(s.state, "wrapper-data.img")
	backup := filepath.Join(filepath.Dir(image), "previous.img")
	hadBackup := true
	stopped := false
	if e = os.Link(target, backup); errors.Is(e, os.ErrNotExist) {
		hadBackup = false
	} else if e != nil {
		if !s.desktop {
			return e
		}
		if e = s.wrapper.control("stop"); e != nil {
			return e
		}
		stopped = true
		info, err := os.Stat(target)
		if err == nil {
			err = copyUserdataFile(target, backup, info)
		}
		if err != nil {
			_ = s.wrapper.control("start")
			return err
		}
	}
	if !stopped {
		if e = s.wrapper.control("stop"); e != nil {
			return conflict("无法停止下载器，原登录会话没有变更。")
		}
	}
	replaced := os.Rename(image, target) == nil
	if replaced && s.wrapper.control("start") == nil {
		deadline := time.Now().Add(45 * time.Second)
		for time.Now().Before(deadline) {
			ok, r := s.wrapperStatus()
			if ok && (len(r) > 0) == signedIn {
				return nil
			}
			time.Sleep(700 * time.Millisecond)
		}
	}
	if replaced {
		e = s.wrapper.control("stop")
		if e == nil {
			if hadBackup {
				e = os.Rename(backup, target)
			} else {
				e = os.Remove(target)
			}
		}
		if e != nil {
			if hadBackup {
				_ = os.Rename(backup, target+".previous.img")
			}
			return conflict("未能恢复下载器会话，请检查下载器连接状态。")
		}
	}
	if hadBackup && s.wrapper.control("start") != nil {
		return conflict("已保留原登录会话，但未能重新启动下载器。")
	}
	return conflict("登录状态未能切换，已恢复原下载器会话。")
}

type webLogin struct {
	server                *server
	mu                    sync.Mutex
	token, phase, message string
	cancel                context.CancelFunc
	codes                 chan string
	parent                context.Context
	running               sync.WaitGroup
	closed                bool
}

func (l *webLogin) shutdown() {
	l.mu.Lock()
	l.closed = true
	if l.cancel != nil {
		l.cancel()
	}
	l.mu.Unlock()
	l.running.Wait()
}

func loginActive(phase string) bool {
	switch phase {
	case "starting", "password", "code", "verifying", "activating", "signing_out":
		return true
	}
	return false
}

var codePattern = regexp.MustCompile(`^[0-9]{6}$`)

func (l *webLogin) set(phase, message string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.phase, l.message = phase, message
}
func (l *webLogin) snapshot(token string) object {
	if l.token == "" || subtle.ConstantTimeCompare([]byte(token), []byte(l.token)) != 1 {
		phase := "idle"
		if loginActive(l.phase) {
			phase = "busy"
		}
		return object{"phase": phase}
	}
	return object{"phase": l.phase, "message": l.message}
}
func (l *webLogin) handle(in input) (any, error, int) {
	l.mu.Lock()
	defer l.mu.Unlock()
	token := read[string](in, "token")
	action := read[string](in, "action")
	switch action {
	case "start":
		account, password := strings.TrimSpace(read[string](in, "account")), read[string](in, "password")
		if account == "" || len(account) > 254 || strings.IndexFunc(account, func(r rune) bool { return !unicode.IsPrint(r) || unicode.IsSpace(r) || r == ':' }) >= 0 {
			return nil, bad("请输入有效的 Apple Music 邮箱或手机号。"), 400
		}
		if password == "" || len(password) > 256 || strings.IndexFunc(password, func(r rune) bool { return !unicode.IsPrint(r) }) >= 0 {
			return nil, bad("请输入 Apple Music 密码，密码不能包含控制字符。"), 400
		}
		if loginActive(l.phase) {
			return nil, conflict("有一个登录正在进行，请等它完成。"), 409
		}
		if l.closed {
			return nil, conflict("下载器正在关闭。"), 409
		}
		parent := l.parent
		if parent == nil {
			parent = context.Background()
		}
		ctx, cancel := context.WithTimeout(parent, 360*time.Second)
		l.token, l.phase, l.message, l.cancel, l.codes = randomToken(), "starting", "正在启动登录环境…", cancel, make(chan string, 1)
		l.running.Add(1)
		go func(codes <-chan string) { defer l.running.Done(); l.run(ctx, cancel, account, password, codes) }(l.codes)
		out := l.snapshot(l.token)
		out["token"] = l.token
		return out, nil, 202
	case "status":
		return l.snapshot(token), nil, 200
	case "code":
		code := read[string](in, "code")
		if !codePattern.MatchString(code) {
			return nil, bad("请输入 6 位验证码。"), 400
		}
		if token == "" || subtle.ConstantTimeCompare([]byte(token), []byte(l.token)) != 1 || l.phase != "code" {
			return nil, conflict("当前登录不在等待验证码。"), 409
		}
		l.codes <- code
		l.phase, l.message = "verifying", "正在验证验证码…"
	case "cancel":
		if token == "" || subtle.ConstantTimeCompare([]byte(token), []byte(l.token)) != 1 || !loginActive(l.phase) {
			return nil, conflict("登录已结束或不属于当前页面。"), 409
		}
		if l.phase == "activating" {
			return nil, conflict("正在切换登录会话，请等待完成。"), 409
		}
		l.cancel()
		l.message = "正在取消登录…"
	default:
		return nil, bad("未知的登录操作。"), 400
	}
	return l.snapshot(token), nil, 200
}
func (l *webLogin) logout() error {
	l.mu.Lock()
	if loginActive(l.phase) {
		l.mu.Unlock()
		return conflict("登录状态正在切换，请等它完成。")
	}
	l.phase, l.message, l.token = "signing_out", "", ""
	l.mu.Unlock()
	defer l.set("idle", "")
	dir, e := os.MkdirTemp(l.server.state, "logout-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(dir)
	image, e := l.server.wrapper.createDisk(dir)
	if e != nil {
		return conflict("退出登录未完成，请检查下载器状态。")
	}
	return l.server.applyWrapper(image, false)
}
func (l *webLogin) run(ctx context.Context, cancel context.CancelFunc, account, password string, codes <-chan string) {
	defer cancel()
	l.diagnostic("starting login VM")
	dir, e := os.MkdirTemp(l.server.state, "login-")
	bootError := "登录环境未能启动，原登录和下载未受影响。"
	if e != nil {
		l.diagnostic("could not create temporary login directory: %T", e)
		l.set("error", bootError)
		return
	}
	defer os.RemoveAll(dir)
	image, e := l.server.wrapper.createDisk(dir)
	if e != nil {
		l.diagnostic("could not create temporary login disk: %T", e)
		l.set("error", bootError)
		return
	}
	e = l.interactive(ctx, dir, account, password, codes)
	password = ""
	l.mu.Lock()
	if errors.Is(ctx.Err(), context.Canceled) {
		l.mu.Unlock()
		l.diagnostic("login cancelled")
		l.set("cancelled", "已取消，原登录未改变。")
		return
	}
	if errors.Is(ctx.Err(), context.DeadlineExceeded) {
		l.mu.Unlock()
		l.diagnostic("login timed out")
		l.set("error", "登录超时，请重新发起。")
		return
	}
	if e != nil {
		l.mu.Unlock()
		var user userError
		if errors.As(e, &user) {
			bootError = user.message
		}
		l.diagnostic("login did not complete: %s", bootError)
		l.set("error", bootError)
		return
	}
	l.phase, l.message = "activating", "已通过验证，正在应用登录会话…"
	l.mu.Unlock()
	l.diagnostic("authentication succeeded; activating wrapper session")
	if e = l.server.applyWrapper(image, true); e != nil {
		var user userError
		if errors.As(e, &user) {
			bootError = user.message
		}
		l.diagnostic("could not activate the session: %s", bootError)
		l.set("error", bootError)
		return
	}
	if e = atomicFile(filepath.Join(l.server.state, "apple-account"), []byte(account+"\n")); e != nil {
		l.set("done", "登录成功，但未能记住账号。")
		return
	}
	l.set("done", "登录成功，下载器已连接。")
	l.diagnostic("wrapper session activated")
}

func (l *webLogin) diagnostic(format string, args ...any) {
	if l.server.desktop {
		log.Printf("Apple Music login: "+format, args...)
	}
}

var appleAuthCode = regexp.MustCompile(`auth error: code=(-?[0-9]{1,12})[, ]`)

func failedLoginPrompt(accountSent, passwordSent, codeRequested, appleRejected bool) string {
	switch {
	case !accountSent:
		return "下载器登录环境在读取账号前退出。请查看运行日志，原登录未改变。"
	case !passwordSent:
		return "下载器登录环境在读取密码前退出。请查看运行日志，原登录未改变。"
	case codeRequested:
		return "Apple 双重认证未完成。请使用本次登录的新验证码，原登录未改变。"
	case appleRejected:
		return "Apple 未通过账号验证，也没有请求验证码。请查看运行日志，原登录未改变。"
	default:
		return "登录程序退出，没有收到 Apple 二次验证请求。请查看运行日志，原登录未改变。"
	}
}

func sendLoginInput(ctx context.Context, w io.Writer, value string, pace time.Duration) error {
	if pace == 0 {
		_, e := fmt.Fprintln(w, value)
		return e
	}
	// Windows QEMU's stdio serial backend can lose characters in a burst.
	data := []byte(value + "\n")
	for i := range data {
		if _, e := w.Write(data[i : i+1]); e != nil {
			return e
		}
		if i == len(data)-1 {
			break
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(pace):
		}
	}
	return nil
}

func (l *webLogin) interactive(ctx context.Context, dir, account, password string, codes <-chan string) error {
	transport, e := l.server.wrapper.locateLogin(dir)
	if e != nil {
		l.diagnostic("could not launch login process: %v", e)
		return e
	}
	exited := false
	defer func() {
		transport.close()
		if !exited {
			transport.kill()
			<-transport.done
		}
	}()
	chunks := make(chan string, 4)
	reader, stop := context.WithCancel(ctx)
	defer stop()
	go func() {
		defer close(chunks)
		b := make([]byte, 4096)
		for {
			n, e := transport.r.Read(b)
			if n > 0 {
				select {
				case chunks <- string(b[:n]):
				case <-reader.Done():
					return
				}
			}
			if e != nil {
				return
			}
		}
	}()
	window := ""
	success := false
	accountSent, passwordSent, codeRequested, appleRejected := false, false, false, false
	var pace time.Duration
	if runtime.GOOS == "windows" && l.server.desktop {
		pace = 8 * time.Millisecond
	}
	send := func(value string) error { return sendLoginInput(ctx, transport.w, value, pace) }
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case code := <-codes:
			l.diagnostic("submitting a verification code")
			if e = send(code); e != nil {
				return e
			}
		case b, ok := <-chunks:
			if !ok {
				select {
				case e = <-transport.done:
					exited = true
				case <-ctx.Done():
					return ctx.Err()
				case <-time.After(8 * time.Second):
					return errors.New("login VM exit timed out")
				}
				if e != nil || !success {
					l.diagnostic("login VM exited: %v", e)
					return conflict(failedLoginPrompt(accountSent, passwordSent, codeRequested, appleRejected))
				}
				return nil
			}
			window = tail(window+b, 8192)
			if _, next, ok := strings.Cut(window, "Apple Music 账号: "); ok {
				window = next
				l.diagnostic("guest requested the account")
				if e = send(account); e != nil {
					return e
				}
				accountSent = true
			}
			if _, next, ok := strings.Cut(window, "Apple Music 密码: "); ok && password != "" {
				window = next
				if e = send(password); e != nil {
					return e
				}
				passwordSent = true
				l.diagnostic("password sent to the guest; waiting for Apple")
				password = ""
				l.set("password", "Apple Music 正在验证账号…")
			}
			if _, next, ok := strings.Cut(window, "2FA code:"); ok {
				window = next
				codeRequested = true
				l.diagnostic("Apple requested a two-factor code")
				l.set("code", "等待 Apple 双重认证验证码。")
			}
			if match := appleAuthCode.FindStringSubmatchIndex(window); match != nil {
				appleRejected = true
				l.diagnostic("Apple authentication error code: %s", window[match[2]:match[3]])
				window = window[match[1]:]
			}
			if strings.Contains(window, "Apple Music 登录程序已退出（0）") {
				success = true
			}
		}
	}
}
