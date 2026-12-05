package main

import (
	"context"
	"encoding/json"
	"net/url"
	"os/exec"
	"regexp"
	"sort"
	"strings"
	"time"
)

var musicPattern = regexp.MustCompile(`(?i)^/([a-z]{2})/(album|song|playlist|music-video|artist)/(?:[^/]+/)?([a-zA-Z0-9.-]+)$`)
var digits = regexp.MustCompile(`^[0-9]{1,20}$`)
var regionPattern = regexp.MustCompile(`^[a-z]{2}$`)

type musicLink struct{ URL, Storefront, Kind, ID, Track string }

func parseLink(raw string) (musicLink, error) {
	u, e := url.Parse(raw)
	if e != nil || len(raw) > 2000 || u.Scheme != "https" || !strings.EqualFold(u.Host, "music.apple.com") || u.User != nil {
		return musicLink{}, bad("请输入 https://music.apple.com 的链接。")
	}
	p := strings.TrimRight(u.Path, "/")
	m := musicPattern.FindStringSubmatch(p)
	if m == nil {
		return musicLink{}, bad("不支持这个 Apple Music 链接类型。")
	}
	kind, region := strings.ToLower(m[2]), strings.ToLower(m[1])
	track := u.Query().Get("i")
	if track != "" && (kind != "album" || !digits.MatchString(track)) {
		return musicLink{}, bad("链接中的曲目编号无效。")
	}
	canonical := url.URL{Scheme: "https", Host: "music.apple.com", Path: "/" + region + "/" + kind + "/" + strings.SplitN(p, "/", 4)[3]}
	if track != "" {
		canonical.RawQuery = url.Values{"i": {track}}.Encode()
	}
	return musicLink{canonical.String(), region, kind, m[3], track}, nil
}
func catalogKey(raw string) string {
	link, e := parseLink(raw)
	if e != nil {
		return "url:" + raw
	}
	if link.Track != "" {
		return link.Storefront + ":song:" + link.Track
	}
	return link.Storefront + ":" + link.Kind + ":" + link.ID
}

type track struct {
	ID            string `json:"id,omitempty"`
	Number        int    `json:"number"`
	Name          string `json:"name"`
	Artist        string `json:"artist,omitempty"`
	ISRC          string `json:"isrc,omitempty"`
	Disc          int    `json:"disc,omitempty"`
	TrackNumber   int    `json:"track_number,omitempty"`
	Duration      int    `json:"duration,omitempty"`
	Artwork       string `json:"artwork,omitempty"`
	State         string `json:"state"`
	Percent       *int   `json:"percent"`
	Path          string `json:"path,omitempty"`
	Playback      string `json:"playback,omitempty"`
	PlaybackError string `json:"playback_error,omitempty"`
	Media         object `json:"media,omitempty"`
}
type catalogEntry struct {
	Name       string `json:"name"`
	URL        string `json:"url"`
	Date       string `json:"date,omitempty"`
	Artist     string `json:"artist,omitempty"`
	Genre      string `json:"genre,omitempty"`
	Artwork    string `json:"artwork,omitempty"`
	Background string `json:"background,omitempty"`
	Foreground string `json:"foreground,omitempty"`
}
type trackPlan struct {
	Title  string        `json:"title"`
	Tracks []track       `json:"tracks"`
	Album  *catalogEntry `json:"album,omitempty"`
}

func ptr(n int) *int { return &n }
func parseTracks(raw string) []track {
	ts := []track{}
	if json.Unmarshal([]byte(raw), &ts) != nil || ts == nil {
		return []track{}
	}
	return ts
}
func (s *server) catalogCommand(ctx context.Context, wait time.Duration, stdin string, dest any, args ...string) error {
	ctx, cancel := context.WithTimeout(ctx, wait)
	defer cancel()
	cmd := exec.CommandContext(ctx, executablePath(s.engine.bundle(), "amdl-catalog"), args...)
	configureChild(cmd)
	cmd.Stdin = strings.NewReader(stdin)
	data, e := cmd.Output()
	if e != nil || json.Unmarshal(data, dest) != nil {
		return userError{502, "暂时无法读取 Apple Music 目录，请检查链接或稍后重试。"}
	}
	return nil
}
func (s *server) plan(ctx context.Context, links []musicLink) ([]trackPlan, error) {
	if len(links) == 0 {
		return []trackPlan{}, nil
	}
	requests := []map[string]string{}
	for _, m := range links {
		requests = append(requests, map[string]string{"storefront": m.Storefront, "kind": m.Kind, "id": m.ID, "track_id": m.Track})
	}
	var plans []trackPlan
	if e := s.catalogCommand(ctx, 55*time.Second, encoded(requests), &plans, "plan"); e != nil {
		return nil, e
	}
	if len(plans) != len(links) {
		return nil, bad("未找到完整的曲目列表，请检查链接。")
	}
	for i := range plans {
		p := &plans[i]
		if len(p.Tracks) == 0 {
			return nil, bad("未找到完整的曲目列表，请检查链接。")
		}
		for j := range p.Tracks {
			t := &p.Tracks[j]
			t.State = "queued"
			t.Percent = ptr(0)
			if p.Album != nil {
				t.Artwork = p.Album.Artwork
			}
		}
	}
	return plans, nil
}
func (s *server) catalog(ctx context.Context, in input) (any, error) {
	q := strings.TrimSpace(read[string](in, "query"))
	if q == "" || len(q) > 2000 {
		return nil, bad("请输入歌手名称或 Apple Music 歌手链接。")
	}
	if read[string](in, "mode") == "album" {
		m, e := parseLink(q)
		if e != nil {
			return nil, e
		}
		if m.Kind != "album" || m.Track != "" {
			return nil, bad("请输入 Apple Music 的专辑链接。")
		}
		p, e := s.plan(ctx, []musicLink{m})
		if e != nil {
			return nil, e
		}
		if p[0].Album == nil {
			return nil, bad("未找到这张专辑。")
		}
		return p[0], nil
	}
	var off int
	if in["offset"] != nil && (json.Unmarshal(in["offset"], &off) != nil || off < 0 || off > 10000) {
		return nil, bad("专辑分页无效。")
	}
	if !strings.Contains(q, "://") {
		region := fallback(read[string](in, "storefront"), "cn")
		if len([]rune(q)) > 100 || !regionPattern.MatchString(region) {
			return nil, bad("请检查歌手名称和搜索地区。")
		}
		out := []catalogEntry{}
		if e := s.catalogCommand(ctx, 28*time.Second, "", &out, "search", region, q); e != nil {
			return nil, e
		}
		if out == nil {
			out = []catalogEntry{}
		}
		return object{"artists": out}, nil
	}
	m, e := parseLink(q)
	if e != nil {
		return nil, e
	}
	if m.Kind != "artist" || !digits.MatchString(m.ID) {
		return nil, bad("请输入 Apple Music 的歌手链接。")
	}
	data := struct {
		Artist catalogEntry   `json:"artist"`
		Albums []catalogEntry `json:"albums"`
		Next   *int           `json:"next"`
	}{Albums: []catalogEntry{}}
	if e = s.catalogCommand(ctx, 45*time.Second, "", &data, "artist", m.Storefront, m.ID); e != nil {
		return nil, e
	}
	sort.SliceStable(data.Albums, func(i, j int) bool {
		a, b := data.Albums[i], data.Albums[j]
		if a.Date != b.Date {
			return a.Date > b.Date
		}
		la, lb := strings.ToLower(a.Name), strings.ToLower(b.Name)
		if la != lb {
			return la < lb
		}
		return a.URL < b.URL
	})
	if data.Albums == nil {
		data.Albums = []catalogEntry{}
	}
	if !read[bool](in, "allAlbums") {
		n := len(data.Albums)
		end := off + 24
		if end < n {
			data.Next = ptr(end)
		}
		data.Albums = data.Albums[min(off, n):min(end, n)]
	}
	if off == 0 {
		canonical := m.URL
		if candidate, e := parseLink(data.Artist.URL); e == nil {
			canonical = candidate.URL
		}
		if e := remember(s.db, canonical, data.Artist.Name, epoch()); e != nil {
			return nil, e
		}
		data.Artist.URL = canonical
	}
	return data, nil
}
