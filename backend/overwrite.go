package main

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"

	"golang.org/x/text/unicode/norm"
	"gopkg.in/yaml.v3"
)

type fingerprint struct {
	Size   int64  `json:"size"`
	Mtime  int64  `json:"mtime_ns"`
	Device uint64 `json:"device"`
	Inode  uint64 `json:"inode"`
	Track  string `json:"track"`
	Number int    `json:"number"`
}
type manifest map[string]fingerprint

func statFingerprint(path string, st os.FileInfo) fingerprint {
	device, inode, ok := fileIdentity(path, st)
	if !ok {
		return fingerprint{}
	}
	return fingerprint{Size: st.Size(), Mtime: st.ModTime().UnixNano(), Device: device, Inode: inode}
}
func snapshotFile(root, raw string) (string, fingerprint) {
	p := audioName(root, raw)
	if p == "" {
		return "", fingerprint{}
	}
	resolved, e := filepath.EvalSymlinks(p)
	if e != nil || resolved != p {
		return "", fingerprint{}
	}
	st, e := os.Lstat(p)
	if e != nil || !st.Mode().IsRegular() || st.Size() == 0 {
		return "", fingerprint{}
	}
	rel, _ := filepath.Rel(root, p)
	identity := statFingerprint(p, st)
	if identity.Size == 0 {
		return "", fingerprint{}
	}
	return rel, identity
}

var folders = map[string]string{"alac": "AM-Lossless", "aac": "AM-AAC", "atmos": "AM-Atmos"}
var formatCodec = map[string]string{"alac": "ALAC", "aac": "AAC", "atmos": "E-AC-3"}
var place = regexp.MustCompile(`\{([^{}]+)\}`)
var unsafeName = regexp.MustCompile(`[/\\<>:"|?*]`)

func render(t string, fields map[string]string) (string, bool) {
	valid := true
	v := place.ReplaceAllStringFunc(t, func(m string) string { value, ok := fields[m[1:len(m)-1]]; valid = valid && ok; return value })
	return v, valid
}
func strOption(paths map[string]any, key, defaultValue string) string {
	if v, ok := paths[key]; ok {
		out, _ := v.(string)
		return out
	}
	return defaultValue
}
func truncate(text string, size int) string {
	r := []rune(text)
	if len(r) > size {
		return string(r[:size])
	}
	return text
}
func planTargets(c candidate, paths map[string]any) map[string]track {
	files := map[string]track{}
	a := c.plan.Album
	dir := strOption(paths, c.format, folders[c.format])
	if a == nil || a.Name == "" || dir == "" {
		return files
	}
	limit, _ := paths["limit-max"].(int)
	if limit <= 0 {
		limit = 200
	}
	artist := truncate(a.Artist, limit)
	fields := map[string]string{"ArtistName": artist, "UrlArtistName": artist, "AlbumName": truncate(a.Name, limit),
		"AlbumId": c.link.ID, "ReleaseDate": a.Date, "ReleaseYear": truncate(a.Date, 4), "Codec": strings.ToUpper(c.format)}
	artistDir, ok := render(strOption(paths, "artist-folder", "{UrlArtistName}"), fields)
	if !ok {
		return files
	}
	albumDir, ok := render(strOption(paths, "album-folder", "{AlbumName}"), fields)
	if !ok {
		return files
	}
	if strings.HasSuffix(artistDir, ".") {
		artistDir = strings.ReplaceAll(artistDir, ".", "")
	}
	artistDir = unsafeName.ReplaceAllString(strings.TrimSpace(artistDir), "_")
	albumDir = unsafeName.ReplaceAllString(strings.TrimSuffix(strings.TrimSpace(strings.TrimSuffix(albumDir, ".")), "."), "_")
	if albumDir == "" {
		return files
	}
	for _, t := range c.plan.Tracks {
		fields["ArtistName"] = truncate(t.Artist, limit)
		fields["SongId"], fields["SongName"], fields["SongNumer"] = t.ID, truncate(t.Name, limit), fmt.Sprintf("%02d", t.Number)
		fields["TrackNumber"], fields["DiscNumber"] = strconv.Itoa(trackNumber(t)), strconv.Itoa(max(1, t.Disc))
		value, ok := render(strOption(paths, "song-file", "{SongNumer}. {SongName}"), fields)
		if ok && value != "" {
			files[filepath.Join(dir, artistDir, albumDir, unsafeName.ReplaceAllString(value, "_")+".m4a")] = t
		}
	}
	return files
}
func trackNumber(t track) int {
	if t.TrackNumber > 0 {
		return t.TrackNumber
	}
	return t.Number
}
func tagsEqual(a, b string) bool {
	return norm.NFC.String(strings.TrimSpace(a)) == norm.NFC.String(strings.TrimSpace(b))
}
func (s *server) verifyAlbumFile(ctx context.Context, root, path, format string, t track, a *catalogEntry) (string, fingerprint) {
	rel, identity := snapshotFile(root, path)
	if rel == "" {
		return "", fingerprint{}
	}
	f, st, e := openAudio(root, filepath.Join(root, rel))
	if e != nil {
		return "", fingerprint{}
	}
	defer f.Close()
	if statFingerprint(f.Name(), st) != identity {
		return "", fingerprint{}
	}
	props, tags, e := s.audio.inspect(ctx, f)
	label, _ := props["codec"].(string)
	codec, _, _ := strings.Cut(label, " ")
	if e != nil || codec != formatCodec[format] || !tagsEqual(tags["title"], t.Name) || !tagsEqual(tags["album"], a.Name) {
		return "", fingerprint{}
	}
	if v := tags["album_artist"]; v != "" && !tagsEqual(v, a.Artist) {
		return "", fingerprint{}
	}
	for k, n := range map[string]int{"track": trackNumber(t), "disc": max(t.Disc, 1)} {
		if v := tags[k]; v != "" {
			v, _, _ = strings.Cut(v, "/")
			if v != strconv.Itoa(n) {
				return "", fingerprint{}
			}
		}
	}
	if t.ISRC != "" && tags["isrc"] != "" && !strings.EqualFold(t.ISRC, tags["isrc"]) {
		return "", fingerprint{}
	}
	if rr, st := snapshotFile(root, path); rr != rel || st != identity {
		return "", fingerprint{}
	}
	identity.Track, identity.Number = t.ID, t.Number
	return rel, identity
}
func (s *server) existing(ctx context.Context, p prepared) ([]manifest, error) {
	result := make([]manifest, len(p.items))
	lookups := map[[2]string]int{}
	for i, c := range p.items {
		result[i] = manifest{}
		if c.link.Kind == "album" && c.link.Track == "" && audioFormat(c.format) {
			lookups[[2]string{catalogKey(c.link.URL), c.format}] = i
		}
	}
	if len(lookups) == 0 || !s.storage(p.directory, false) {
		return result, nil
	}
	old, e := query(s.db, scanJob, "SELECT "+jobFields+" FROM jobs WHERE state IN ('completed','failed') AND COALESCE(NULLIF(directory,''),?)=? ORDER BY id DESC", s.music, p.directory)
	if e != nil {
		return nil, e
	}
	for _, j := range old {
		i, ok := lookups[[2]string{catalogKey(j.URL), j.Format}]
		if !ok {
			continue
		}
		for _, prior := range parseTracks(j.Tracks) {
			if prior.State != "completed" || prior.Path == "" {
				continue
			}
			for _, t := range p.items[i].plan.Tracks {
				if prior.Number != t.Number || prior.Name != t.Name || (prior.ID != "" && prior.ID != t.ID) {
					continue
				}
				if rel, v := snapshotFile(p.directory, prior.Path); rel != "" {
					v.Track, v.Number = t.ID, t.Number
					result[i][rel] = v
				}
				break
			}
		}
	}
	var settings struct {
		Paths map[string]any `yaml:"paths"`
	}
	if b, e := os.ReadFile(filepath.Join(s.state, "config.yaml")); e == nil {
		_ = yaml.Unmarshal(b, &settings)
	}
	for _, i := range lookups {
		c := p.items[i]
		for path, t := range planTargets(c, settings.Paths) {
			if ctx.Err() != nil {
				return nil, ctx.Err()
			}
			if _, seen := result[i][path]; seen {
				continue
			}
			if rel, v := s.verifyAlbumFile(ctx, p.directory, path, c.format, t, c.plan.Album); rel != "" {
				result[i][rel] = v
			}
		}
	}
	return result, nil
}
