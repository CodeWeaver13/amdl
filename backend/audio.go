package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"math"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

var audioSuffixes = map[string]bool{".m4a": true, ".mp3": true, ".flac": true, ".wav": true, ".opus": true, ".ogg": true, ".aac": true}
var codecs = map[string]string{"alac": "ALAC", "aac": "AAC", "flac": "FLAC", "mp3": "MP3", "eac3": "E-AC-3", "ac3": "AC-3", "opus": "Opus", "vorbis": "Vorbis"}
var durationPattern = regexp.MustCompile(`Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)`)
var audioPattern = regexp.MustCompile(`(?m)^\s*Stream[^\n]*? Audio: ([a-zA-Z0-9_]+)([^\n]*)`)
var hzPattern = regexp.MustCompile(`\b(\d+) Hz\b`)
var depthPatterns = []*regexp.Regexp{regexp.MustCompile(`\((\d+) bit\)`), regexp.MustCompile(`pcm_[suf](\d+)`), regexp.MustCompile(`\b[su](8|16)p?\b`)}
var audioTags = regexp.MustCompile(`(?mi)^ {4}(title|album|album_artist|track|disc|ISRC)\s*:\s*([^\r\n]*)$`)
var byteRange = regexp.MustCompile(`^bytes=([0-9]{0,18})-([0-9]{0,18})$`)

func audioName(root, raw string) string {
	if raw == "" || len(raw) > 4096 {
		return ""
	}
	p := raw
	if !filepath.IsAbs(raw) {
		p = filepath.Join(root, raw)
	}
	p = filepath.Clean(p)
	if !under(root, p) || !audioSuffixes[strings.ToLower(filepath.Ext(p))] {
		return ""
	}
	return p
}
func safeAudio(root, raw string) string {
	p := audioName(root, raw)
	if p == "" {
		return ""
	}
	resolved, e := filepath.EvalSymlinks(p)
	if e != nil || !under(root, resolved) {
		return ""
	}
	st, e := os.Stat(resolved)
	if e != nil || !st.Mode().IsRegular() || st.Size() == 0 {
		return ""
	}
	return resolved
}
func audioProperties(report string) object {
	out := object{}
	if m := durationPattern.FindStringSubmatch(report); m != nil {
		seconds, _ := strconv.ParseFloat(m[3], 64)
		out["duration_seconds"] = int(math.Round(float64(id(m[1])*3600+id(m[2])*60) + seconds))
	}
	m := audioPattern.FindStringSubmatch(report)
	if m == nil {
		return out
	}
	codec, description := m[1], m[2]
	name := fallback(codecs[codec], codec)
	if strings.HasPrefix(codec, "pcm_") {
		name = "PCM"
	}
	if codec == "eac3" && strings.Contains(description, "Atmos") {
		name += " (Dolby Atmos)"
	}
	out["codec"] = name
	if hz := hzPattern.FindStringSubmatch(description); hz != nil {
		out["sample_rate"] = id(hz[1])
	}
	if codec == "alac" || codec == "flac" || codec == "wavpack" || codec == "ape" || strings.HasPrefix(codec, "pcm_") {
		for i, re := range depthPatterns {
			value := description
			if i == 1 {
				value = codec
			}
			if bit := re.FindStringSubmatch(value); bit != nil {
				out["bit_depth"] = id(bit[1])
				break
			}
		}
	}
	return out
}

type audioService struct {
	ffmpeg, cache         string
	previewLock, metaLock sync.Mutex
	meta                  map[string]object
	tags                  map[string]object
	pending               map[string]bool
	slots                 chan struct{}
}

func newAudioService(app, cacheHome string) *audioService {
	return &audioService{ffmpeg: appBinary(app, "ffmpeg"), cache: filepath.Join(cacheHome, "playback-cache"), meta: map[string]object{}, tags: map[string]object{}, pending: map[string]bool{}, slots: make(chan struct{}, 2)}
}
func stamp(p string, st os.FileInfo) string {
	return fmt.Sprintf("%s:%d:%d", p, st.Size(), st.ModTime().UnixNano())
}
func (a *audioService) inspect(ctx context.Context, f *os.File) (object, map[string]string, error) {
	ctx, cancel := context.WithTimeout(ctx, 8*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, a.ffmpeg, "-hide_banner", "-nostdin", "-i", inputPath(f), "-map", "0:a:0", "-c", "copy", "-t", "0", "-f", "null", "-")
	var report bytes.Buffer
	audioFileArg(cmd, f)
	configureChild(cmd)
	cmd.Stderr = &report
	e := cmd.Run()
	description, _, _ := strings.Cut(report.String(), "Output #0")
	tags := map[string]string{}
	for _, m := range audioTags.FindAllStringSubmatch(description, -1) {
		tags[strings.ToLower(m[1])] = strings.TrimSpace(m[2])
	}
	return audioProperties(description), tags, e
}
func (a *audioService) metadata(root, p string) (object, bool) {
	result := object{"extension": strings.ToLower(filepath.Ext(p))}
	st, e := os.Stat(p)
	if e != nil {
		return result, false
	}
	key := stamp(p, st)
	a.metaLock.Lock()
	defer a.metaLock.Unlock()
	if m, ok := a.meta[key]; ok {
		for k, v := range m {
			result[k] = v
		}
		return result, false
	}
	if !a.pending[key] && len(a.pending) < 20 {
		a.pending[key] = true
		go func() {
			a.slots <- struct{}{}
			var m object
			if f, _, e := openAudio(root, p); e == nil {
				m, _, _ = a.inspect(context.Background(), f)
				f.Close()
			}
			<-a.slots
			a.metaLock.Lock()
			defer a.metaLock.Unlock()
			delete(a.pending, key)
			if len(a.meta) >= 2048 {
				for k := range a.meta {
					delete(a.meta, k)
					break
				}
			}
			a.meta[key] = m
		}()
	}
	return result, true
}
func (a *audioService) browser(ctx context.Context, root, p, format string) (*os.File, string, error) {
	f, st, e := openAudio(root, p)
	if e != nil {
		return nil, "", e
	}
	ext := strings.ToLower(filepath.Ext(p))
	if ext == ".mp3" {
		return f, "audio/mpeg", nil
	}
	if ext == ".m4a" && format == "aac" {
		return f, "audio/mp4", nil
	}
	defer f.Close()
	a.previewLock.Lock()
	defer a.previewLock.Unlock()
	if e = os.MkdirAll(a.cache, 0700); e != nil {
		return nil, "", e
	}
	hash := sha256.Sum256([]byte(stamp(p, st)))
	out := filepath.Join(a.cache, hex.EncodeToString(hash[:])+".mp3")
	if _, e = os.Stat(out); errors.Is(e, os.ErrNotExist) {
		temp, e := os.CreateTemp(a.cache, "preview-")
		if e != nil {
			return nil, "", e
		}
		name := temp.Name()
		temp.Close()
		defer os.Remove(name)
		ctx, cancel := context.WithTimeout(ctx, 50*time.Second)
		defer cancel()
		cmd := exec.CommandContext(ctx, a.ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", inputPath(f),
			"-map", "0:a:0", "-map_metadata", "-1", "-vn", "-c:a", "libmp3lame", "-ac", "2", "-b:a", "192k", "-f", "mp3", name)
		audioFileArg(cmd, f)
		configureChild(cmd)
		if e = cmd.Run(); e != nil {
			return nil, "", e
		}
		if x, e := os.Stat(name); e != nil || x.Size() == 0 {
			return nil, "", fmt.Errorf("empty audio preview")
		}
		if e = os.Rename(name, out); e != nil {
			return nil, "", e
		}
	}
	_ = os.Chtimes(out, time.Now(), time.Now())
	a.trimPreviews(out)
	stream, e := os.Open(out)
	return stream, "audio/mpeg", e
}
func (a *audioService) trimPreviews(preserved string) {
	type cacheEntry struct {
		path string
		st   os.FileInfo
	}
	files, _ := filepath.Glob(filepath.Join(a.cache, "*.mp3"))
	entries := []cacheEntry{}
	var size int64
	for _, p := range files {
		if st, e := os.Stat(p); e == nil {
			size += st.Size()
			if p != preserved {
				entries = append(entries, cacheEntry{p, st})
			}
		}
	}
	sort.Slice(entries, func(i, j int) bool { return entries[i].st.ModTime().Before(entries[j].st.ModTime()) })
	for _, v := range entries {
		if size <= 256<<20 {
			break
		}
		if os.Remove(v.path) == nil {
			size -= v.st.Size()
		}
	}
}
func (s *server) serveAudio(w http.ResponseWriter, r *http.Request, i int64, index int) {
	j, e := s.jobByID(i)
	if e != nil || j.Format == "mv" {
		http.NotFound(w, r)
		return
	}
	tracks := parseTracks(j.Tracks)
	root := fallback(j.Directory, s.music)
	if index < 0 || index >= len(tracks) || tracks[index].State != "completed" || !s.storage(root, false) {
		http.NotFound(w, r)
		return
	}
	p := safeAudio(root, tracks[index].Path)
	if p == "" {
		http.NotFound(w, r)
		return
	}
	f, mime, e := s.audio.browser(r.Context(), root, p, j.Format)
	if e != nil {
		http.Error(w, "音频暂不可用", 503)
		return
	}
	defer f.Close()
	st, e := f.Stat()
	if e != nil {
		http.Error(w, "音频暂不可用", 503)
		return
	}
	h := w.Header()
	h.Set("Content-Type", mime)
	if s.desktop {
		// Keep desktop audition files in the managed userdata cache only.
		h.Set("Cache-Control", "no-store")
	} else {
		h.Set("Cache-Control", "private, no-cache")
	}
	h.Set("Cross-Origin-Resource-Policy", "same-origin")
	if rg := r.Header.Get("Range"); rg != "" {
		m := byteRange.FindStringSubmatch(rg)
		if m == nil || (m[1] == "" && id(m[2]) == 0) || id(m[1]) >= st.Size() || (m[1] != "" && m[2] != "" && id(m[2]) < id(m[1])) {
			h.Set("Content-Range", fmt.Sprintf("bytes */%d", st.Size()))
			w.WriteHeader(416)
			return
		}
	}
	http.ServeContent(w, r, filepath.Base(f.Name()), st.ModTime(), f)
}
func (s *server) playback() (object, error) {
	all, e := query(s.db, scanJob, "SELECT "+jobFields+" FROM jobs WHERE state!='queued' ORDER BY id")
	if e != nil {
		return nil, e
	}
	items := []object{}
	aliases, seen := map[string]string{}, map[string]string{}
	dirs := map[string]bool{}
	skipped := 0
	for _, j := range all {
		if j.Format == "mv" {
			continue
		}
		root := fallback(j.Directory, s.music)
		if _, ok := dirs[root]; !ok {
			dirs[root] = s.storage(root, false)
		}
		for i, t := range parseTracks(j.Tracks) {
			if t.State != "completed" {
				continue
			}
			p := ""
			if dirs[root] {
				p = safeAudio(root, t.Path)
			}
			if p == "" {
				skipped++
				continue
			}
			key := fmt.Sprintf("%d:%d", j.ID, i)
			if first := seen[p]; first != "" {
				aliases[key] = first
				continue
			}
			seen[p] = key
			items = append(items, object{"key": key, "name": t.Name, "artist": t.Artist, "artwork": t.Artwork, "src": fmt.Sprintf("/api/audio/%d/%d", j.ID, i)})
		}
	}
	return object{"items": items, "aliases": aliases, "unavailable": skipped}, nil
}
func (s *server) jobInfo(i int64) (object, error) {
	j, e := s.jobByID(i)
	if e != nil {
		return nil, missing("任务不存在。")
	}
	tracks := parseTracks(j.Tracks)
	if len(tracks) == 0 {
		tracks = legacyTracks(j.Log, j.State)
	}
	root := fallback(j.Directory, s.music)
	ready := s.storage(root, false)
	pending := false
	for i := range tracks {
		t := &tracks[i]
		if j.State != "running" {
			if t.State == "running" {
				t.State = "interrupted"
			}
			if t.State == "queued" && j.State != "queued" {
				t.State = "not_started"
				if j.State == "cancelled" {
					t.State = "cancelled"
				}
			}
		}
		raw := t.Path
		t.Path = ""
		if j.Format == "mv" || t.State != "completed" {
			continue
		}
		switch {
		case raw == "":
			t.PlaybackError = "找不到原下载的音频文件记录"
		case !ready:
			t.PlaybackError = "原下载目录不可访问"
		default:
			if p := safeAudio(root, raw); p != "" {
				t.Playback = fmt.Sprintf("%d:%d", j.ID, i)
				var loading bool
				t.Media, loading = s.audio.metadata(root, p)
				pending = pending || loading
			} else {
				t.PlaybackError = "原目录中的音频文件不存在或不可读"
			}
		}
	}
	return object{"log": j.Log, "tracks": tracks, "media_pending": pending}, nil
}
