package main

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"regexp"
	"strings"
	"sync"
	"time"
	"unicode/utf8"
)

type candidate struct {
	link   musicLink
	format string
	plan   trackPlan
}
type prepared struct {
	directory string
	submitted int
	items     []candidate
}
type offer struct {
	expiry     time.Time
	prepared   prepared
	identities []manifest
}
type offerStore struct {
	sync.Mutex
	items map[string]offer
}

func randomToken() string {
	var b [24]byte
	_, _ = rand.Read(b[:])
	return base64.RawURLEncoding.EncodeToString(b[:])
}
func (o *offerStore) take(key string) (offer, error) {
	o.Lock()
	defer o.Unlock()
	v, ok := o.items[key]
	delete(o.items, key)
	if !ok || time.Now().After(v.expiry) {
		return offer{}, bad("覆盖确认已过期，请重新加入下载。")
	}
	return v, nil
}
func (o *offerStore) issue(p prepared, m []manifest, replaced bool) object {
	now := time.Now()
	key := randomToken()
	o.Lock()
	if o.items == nil {
		o.items = map[string]offer{}
	}
	for k, v := range o.items {
		if now.After(v.expiry) {
			delete(o.items, k)
		}
	}
	for len(o.items) >= 24 {
		for k := range o.items {
			delete(o.items, k)
			break
		}
	}
	o.items[key] = offer{now.Add(3 * time.Minute), p, m}
	o.Unlock()
	albums := []object{}
	for i, v := range m {
		if len(v) > 0 {
			item := p.items[i]
			albums = append(albums, object{"title": item.plan.Title, "format": item.format, "files": len(v), "tracks": len(item.plan.Tracks)})
		}
	}
	return object{"confirmation": object{"token": key, "directory": p.directory, "albums": albums, "changed": replaced}}
}
func (s *server) active(q querier, directory string) (map[[2]string]bool, error) {
	pairs, e := query(q, func(r scanner) ([2]string, error) {
		var p [2]string
		e := r.Scan(&p[0], &p[1])
		p[0] = catalogKey(p[0])
		return p, e
	},
		"SELECT url,format FROM jobs WHERE state IN ('queued','running') AND COALESCE(NULLIF(directory,''),?)=?", s.music, directory)
	if e != nil {
		return nil, e
	}
	out := map[[2]string]bool{}
	for _, p := range pairs {
		out[p] = true
	}
	return out, nil
}
func (s *server) prepare(ctx context.Context, items []candidate, dest string) (prepared, error) {
	directory, format, e := s.defaults(s.db)
	if e != nil {
		return prepared{}, e
	}
	p := prepared{directory: fallback(dest, directory), submitted: len(items)}
	if s.desktop && !s.storage(p.directory, true) {
		return prepared{}, bad("请先在设置中选择一个可写的下载目录。")
	}
	a, e := s.active(s.db, p.directory)
	if e != nil {
		return prepared{}, e
	}
	links := []musicLink{}
	for _, c := range items {
		c.format = fallback(c.format, format)
		if a[[2]string{catalogKey(c.link.URL), c.format}] {
			continue
		}
		p.items = append(p.items, c)
		links = append(links, c.link)
	}
	plans, e := s.plan(ctx, links)
	if e != nil {
		return prepared{}, e
	}
	for i := range p.items {
		p.items[i].plan = plans[i]
	}
	return p, nil
}
func (s *server) addJobs(ctx context.Context, in input) (object, error, int) {
	var p prepared
	var approved []manifest
	var e error
	choice := ""
	switch {
	case in["token"] != nil:
		choice = read[string](in, "overwrite")
		if choice != "keep" && choice != "replace" {
			return nil, bad("请选择保留或覆盖已有文件。"), 400
		}
		old, err := s.offers.take(read[string](in, "token"))
		if err != nil {
			return nil, err, 400
		}
		p, approved = old.prepared, old.identities
	case in["repeat_job"] != nil:
		i := read[int64](in, "repeat_job")
		if !validID(i) {
			return nil, bad("任务编号无效。"), 400
		}
		old, err := s.jobByID(i)
		m, x := parseLink(old.URL)
		if err != nil || x != nil || m.Kind != "album" || m.Track != "" || !isTerminal(old.State) || !audioFormat(old.Format) {
			return nil, bad("找不到可再次下载的专辑任务。"), 400
		}
		p, e = s.prepare(ctx, []candidate{{link: m, format: old.Format}}, fallback(old.Directory, s.music))
	default:
		format := read[string](in, "format")
		if in["format"] != nil && string(in["format"]) != "null" && !audioFormat(format) && format != "mv" {
			return nil, bad("请选择有效的下载格式。"), 400
		}
		unique := map[string]bool{}
		all := []string{}
		for _, r := range strings.Fields(read[string](in, "links")) {
			if !unique[r] {
				unique[r] = true
				all = append(all, r)
			}
		}
		if len(all) < 1 || len(all) > 12 {
			return nil, bad("请填写 1 到 12 个 Apple Music 链接。"), 400
		}
		unique = map[string]bool{}
		items := []candidate{}
		for _, raw := range all {
			m, e := parseLink(raw)
			if e != nil {
				return nil, e, 400
			}
			if m.Kind == "artist" {
				return nil, bad("请在「歌手专辑」打开歌手链接，再选一张专辑。"), 400
			}
			if format != "" && ((m.Kind == "music-video") != (format == "mv")) {
				return nil, bad("音乐视频请选择音乐视频格式，音频链接请选择音频格式。"), 400
			}
			f := format
			if m.Kind == "music-video" {
				f = "mv"
			}
			key := catalogKey(m.URL)
			if !unique[key] {
				unique[key] = true
				items = append(items, candidate{link: m, format: f})
			}
		}
		p, e = s.prepare(ctx, items, "")
	}
	if e != nil {
		return nil, e, 400
	}
	matches, e := s.existing(ctx, p)
	if e != nil {
		return nil, e, 400
	}
	if ctx.Err() != nil {
		return nil, ctx.Err(), 400
	}
	has := false
	for _, x := range matches {
		has = has || len(x) > 0
	}
	if has && (approved == nil || (choice == "replace" && !reflect.DeepEqual(approved, matches))) {
		return s.offers.issue(p, matches, approved != nil), nil, 200
	}
	out, e := tx(s.db, func(t *sql.Tx) (object, error) {
		a, e := s.active(t, p.directory)
		if e != nil {
			return nil, e
		}
		var waiting int
		if e = t.QueryRow("SELECT COUNT(*) FROM jobs WHERE state='queued'").Scan(&waiting); e != nil {
			return nil, e
		}
		ids := []int64{}
		kept := 0
		for i, item := range p.items {
			key := [2]string{catalogKey(item.link.URL), item.format}
			if a[key] {
				continue
			}
			found := matches[i]
			if choice == "keep" {
				present := map[int]bool{}
				for _, v := range found {
					present[v.Number] = true
				}
				if len(present) == len(item.plan.Tracks) {
					kept++
					continue
				}
			}
			if waiting+len(ids) >= 30 {
				return nil, bad("队列已有 30 个等待任务，请稍后再添加。")
			}
			if choice != "replace" {
				found = manifest{}
			}
			i, e := nextID(t, "jobs")
			if e != nil {
				return nil, e
			}
			now := epoch()
			if _, e = t.Exec("INSERT INTO jobs(id,url,format,created,tracks,directory,title,overwrite_files) VALUES (?,?,?,?,?,?,?,?)",
				i, item.link.URL, item.format, now, encoded(item.plan.Tracks), p.directory, item.plan.Title, encoded(found)); e != nil {
				return nil, e
			}
			if e = remember(t, item.link.URL, item.plan.Title, now); e != nil {
				return nil, e
			}
			ids = append(ids, i)
		}
		return object{"added": len(ids), "ids": ids, "kept": kept, "duplicates": p.submitted - len(ids) - kept}, nil
	})
	if e != nil {
		return nil, e, 400
	}
	s.notify()
	status := 200
	if out["added"].(int) > 0 {
		status = 201
	}
	return out, nil, status
}

var ansi = regexp.MustCompile("\x1b" + `\[[0-?]*[ -/]*[@-~]`)
var resultLine = regexp.MustCompile(`Completed: (\d+)/(\d+).*?Warnings: (\d+).*?Errors: (\d+)`)
var progressLine = regexp.MustCompile(`^(?:Downloading|Decrypting)\.\.\.\s+(\d{1,3})%`)
var trackHeader = regexp.MustCompile(`^Track (\d+) of \d+:`)
var trackTitle = regexp.MustCompile(`^(\d+)\.\s+(.+)$`)

type progress struct {
	mu           sync.Mutex
	tracks       []track
	live         int
	log, partial string
	summary      [4]int64
}

func tail(raw string, n int) string {
	if len(raw) > n {
		raw = raw[len(raw)-n:]
		for len(raw) > 0 && !utf8.RuneStart(raw[0]) {
			raw = raw[1:]
		}
	}
	return raw
}
func (p *progress) Write(b []byte) (int, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	raw := p.partial + string(b)
	start := 0
	for i := range raw {
		if raw[i] == '\r' || raw[i] == '\n' {
			p.line(raw[start:i])
			start = i + 1
		}
	}
	p.partial = tail(raw[start:], 16000)
	return len(b), nil
}
func (p *progress) finish(state string) {
	if p.live < 0 {
		return
	}
	t := &p.tracks[p.live]
	t.State = state
	if state == "completed" {
		t.Percent = ptr(100)
	}
	p.live = -1
}
func (p *progress) line(raw string) {
	line := strings.TrimSpace(ansi.ReplaceAllString(raw, ""))
	if line == "" {
		return
	}
	if payload, ok := strings.CutPrefix(line, "AMDL_TRACK "); ok {
		var e struct {
			Kind, ID, Name, State, Path string
			Number                      int
		}
		if json.Unmarshal([]byte(payload), &e) != nil {
			return
		}
		if e.Kind == "start" {
			p.finish("interrupted")
			i := -1
			secondary, count := -1, 0
			if e.Number <= 0 {
				e.Number = len(p.tracks) + 1
			}
			for index, v := range p.tracks {
				if v.ID == e.ID && v.Number == e.Number {
					i = index
					break
				}
				if e.ID != "" && v.ID == e.ID && v.State == "queued" {
					secondary, count = index, count+1
				}
			}
			if i < 0 && count == 1 {
				i = secondary
			}
			if i < 0 {
				i = len(p.tracks)
				p.tracks = append(p.tracks, track{ID: e.ID, Number: e.Number, Name: e.Name})
			}
			p.live = i
			t := &p.tracks[i]
			t.State = "running"
			t.Percent = nil
		} else if e.Kind == "finish" && (e.State == "completed" || e.State == "failed" || e.State == "unavailable") {
			if p.live >= 0 && e.State == "completed" && len(e.Path) <= 4096 {
				p.tracks[p.live].Path = e.Path
			}
			p.finish(e.State)
		}
		return
	}
	p.log = tail(p.log+line+"\n", 16000)
	if m := resultLine.FindStringSubmatch(line); m != nil {
		for i := 0; i < 4; i++ {
			p.summary[i] = id(m[i+1])
		}
	}
	if m := progressLine.FindStringSubmatch(line); m != nil && p.live >= 0 {
		value := int(id(m[1]))
		t := &p.tracks[p.live]
		if value <= 100 && (t.Percent == nil || *t.Percent < value) {
			t.Percent = ptr(value)
		}
	}
}
func legacyTracks(log, state string) []track {
	result := []track{}
	summaries := resultLine.FindAllStringSubmatch(log, -1)
	complete := false
	if n := len(summaries); n > 0 && state == "completed" {
		m := summaries[n-1]
		complete = m[1] == m[2] && m[3] == "0" && m[4] == "0"
	}
	n := 0
	for _, raw := range strings.Split(log, "\n") {
		text := strings.TrimSpace(raw)
		if m := trackHeader.FindStringSubmatch(text); m != nil {
			n = int(id(m[1]))
		} else if m := trackTitle.FindStringSubmatch(text); m != nil && n > 0 && id(m[1]) == int64(n) {
			t := track{Number: n, Name: m[2], State: "unknown"}
			if complete {
				t.State = "completed"
				t.Percent = ptr(100)
			}
			result = append(result, t)
			n = 0
		}
	}
	return result
}
func (s *server) notify() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}
func (s *server) inSwitch() bool {
	s.switchLock.Lock()
	defer s.switchLock.Unlock()
	return s.switching
}
func (s *server) worker(ctx context.Context) {
	for ctx.Err() == nil {
		if !s.inSwitch() {
			ok, e := s.takeNext(ctx)
			if e != nil {
				log.Printf("queue: %v", e)
			}
			if ok {
				continue
			}
		}
		select {
		case <-ctx.Done():
			return
		case <-s.wake:
		case <-time.After(5 * time.Second):
		}
	}
}
func (s *server) takeNext(ctx context.Context) (bool, error) {
	jobs, e := query(s.db, scanJob, "SELECT "+jobFields+" FROM jobs WHERE state='queued' ORDER BY id")
	if e != nil || len(jobs) == 0 {
		return false, e
	}
	online, regions := s.wrapperStatus()
	if !online || len(regions) == 0 || !s.engine.ready() {
		return false, nil
	}
	for _, j := range jobs {
		if !s.storage(fallback(j.Directory, s.music), true) {
			if j.Message != "等待下载目录可用" {
				_, _ = s.db.Exec("UPDATE jobs SET message='等待下载目录可用' WHERE id=? AND state='queued'", j.ID)
			}
			continue
		}
		select {
		case <-ctx.Done():
			return false, nil
		case s.device <- struct{}{}:
		}
		defer func() { <-s.device }()
		if s.inSwitch() {
			return false, nil
		}
		count, e := changed(s.db.Exec("UPDATE jobs SET state='running',message='' WHERE id=? AND state='queued'", j.ID))
		if e != nil || count == 0 {
			return false, e
		}
		return true, s.process(ctx, j)
	}
	return false, nil
}
func (s *server) process(ctx context.Context, j job) error {
	p := &progress{tracks: parseTracks(j.Tracks), live: -1}
	ctx, cancel := context.WithTimeout(ctx, time.Hour)
	defer cancel()
	args := []string{"--config", filepath.Join(s.state, "config.yaml")}
	if s.desktop {
		args = append(args, "--lite-server", s.wrapperURL)
	}
	if j.Format == "aac" || j.Format == "atmos" {
		args = append(args, "--"+j.Format)
	}
	args = append(args, "--", j.URL)
	cmd := exec.CommandContext(ctx, executablePath(s.engine.bundle(), "amdl"), args...)
	cmd.Dir = fallback(j.Directory, s.music)
	clean := []string{}
	for _, v := range os.Environ() {
		if !strings.HasPrefix(v, "AMDL_OVERWRITE_MANIFEST=") {
			clean = append(clean, v)
		}
	}
	cmd.Env = append(clean, "NO_COLOR=1", "TERM=dumb", "AMDL_TRACK_EVENTS=1", "PATH="+binaryDirectory(s.app)+string(os.PathListSeparator)+os.Getenv("PATH"))
	if j.Manifest != "" && j.Manifest != "{}" {
		f, e := os.CreateTemp(s.state, "overwrite-")
		if e != nil {
			return s.failJob(j.ID, "无法写入覆盖确认。")
		}
		defer os.Remove(f.Name())
		_, e = f.WriteString(j.Manifest)
		closeErr := f.Close()
		if e != nil || closeErr != nil {
			return s.failJob(j.ID, "无法写入覆盖确认。")
		}
		cmd.Env = append(cmd.Env, "AMDL_OVERWRITE_MANIFEST="+f.Name())
	}
	cmd.Stdout, cmd.Stderr = p, p
	configureChild(cmd)
	cmd.WaitDelay = 5 * time.Second
	if e := cmd.Start(); e != nil {
		return s.failJob(j.ID, "下载器未能启动。")
	}
	done := make(chan error, 1)
	go func() { done <- cmd.Wait() }()
	tick := time.NewTicker(time.Second)
	defer tick.Stop()
	for {
		select {
		case <-tick.C:
			p.mu.Lock()
			_, _ = s.db.Exec("UPDATE jobs SET log=?,tracks=? WHERE id=?", p.log, encoded(p.tracks), j.ID)
			p.mu.Unlock()
		case err := <-done:
			p.line(p.partial)
			p.finish("interrupted")
			for i := range p.tracks {
				if p.tracks[i].State == "queued" {
					p.tracks[i].State = "not_started"
				}
			}
			state, message := "failed", "没有成功处理的曲目，请查看日志"
			if err == nil && p.summary[0] > 0 && p.summary[3] == 0 {
				state = "completed"
				message = fmt.Sprintf("处理完成 %d/%d", p.summary[0], p.summary[1])
				if p.summary[2] > 0 {
					message += fmt.Sprintf("，%d 项提示", p.summary[2])
				}
			} else if errors.Is(ctx.Err(), context.DeadlineExceeded) {
				message = "任务超过 1 小时"
			} else if ctx.Err() != nil {
				message = "服务停止，任务中断"
			} else if err != nil {
				message = fmt.Sprintf("下载器退出码 %d，请查看日志", cmd.ProcessState.ExitCode())
			}
			_, err = s.db.Exec("UPDATE jobs SET state=?,message=?,log=?,tracks=? WHERE id=?", state, message, p.log, encoded(p.tracks), j.ID)
			return err
		}
	}
}
func (s *server) failJob(i int64, message string) error {
	_, e := s.db.Exec("UPDATE jobs SET state='failed',message=? WHERE id=?", message, i)
	return e
}
