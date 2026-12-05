package main

import (
	"database/sql"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"time"
	"unicode"
)

type querier interface {
	Exec(string, ...any) (sql.Result, error)
	Query(string, ...any) (*sql.Rows, error)
	QueryRow(string, ...any) *sql.Row
}
type scanner interface{ Scan(...any) error }

func query[T any](q querier, scan func(scanner) (T, error), statement string, args ...any) ([]T, error) {
	rows, e := q.Query(statement, args...)
	if e != nil {
		return nil, e
	}
	defer rows.Close()
	out := []T{}
	for rows.Next() {
		v, e := scan(rows)
		if e != nil {
			return nil, e
		}
		out = append(out, v)
	}
	return out, rows.Err()
}
func changed(r sql.Result, e error) (int64, error) {
	if e != nil {
		return 0, e
	}
	return r.RowsAffected()
}
func tx[T any](db *sql.DB, f func(*sql.Tx) (T, error)) (v T, e error) {
	t, e := db.Begin()
	if e != nil {
		return
	}
	defer t.Rollback()
	v, e = f(t)
	if e == nil {
		e = t.Commit()
	}
	return
}
func (s *server) initialize() error {
	_, e := tx(s.db, func(t *sql.Tx) (bool, error) {
		statements := []string{
			`CREATE TABLE IF NOT EXISTS jobs (id INTEGER PRIMARY KEY,url TEXT NOT NULL,format TEXT NOT NULL,created INTEGER NOT NULL,state TEXT NOT NULL DEFAULT 'queued',log TEXT NOT NULL DEFAULT '',message TEXT NOT NULL DEFAULT '',tracks TEXT NOT NULL DEFAULT '[]',directory TEXT NOT NULL DEFAULT '',overwrite_files TEXT NOT NULL DEFAULT '{}',title TEXT NOT NULL DEFAULT '')`,
			`CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY,value TEXT NOT NULL)`,
			`CREATE TABLE IF NOT EXISTS link_history (id INTEGER PRIMARY KEY,url TEXT NOT NULL UNIQUE,title TEXT NOT NULL DEFAULT '',alias TEXT NOT NULL DEFAULT '',last_used INTEGER NOT NULL)`,
		}
		var oldHistory int
		if e := t.QueryRow("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='link_history'").Scan(&oldHistory); e != nil {
			return false, e
		}
		for _, q := range statements {
			if _, e := t.Exec(q); e != nil {
				return false, e
			}
		}
		cols, e := query(t, func(r scanner) (string, error) {
			var name string
			var a, b, c, d, e any
			err := r.Scan(&a, &name, &b, &c, &d, &e)
			return name, err
		}, "PRAGMA table_info(jobs)")
		if e != nil {
			return false, e
		}
		have := map[string]bool{}
		for _, col := range cols {
			have[col] = true
		}
		for col, def := range map[string]string{"tracks": "[]", "directory": "", "overwrite_files": "{}", "title": ""} {
			if !have[col] {
				if _, e := t.Exec("ALTER TABLE jobs ADD COLUMN " + col + " TEXT NOT NULL DEFAULT '" + def + "'"); e != nil {
					return false, e
				}
			}
		}
		if oldHistory == 0 {
			if _, e := t.Exec("INSERT INTO link_history (url,last_used) SELECT url,MAX(created) FROM jobs GROUP BY url"); e != nil {
				return false, e
			}
		}
		if !have["title"] {
			if _, e := t.Exec("UPDATE jobs SET title=COALESCE((SELECT title FROM link_history WHERE url=jobs.url),'')"); e != nil {
				return false, e
			}
		}
		for _, table := range []string{"jobs", "link_history"} {
			if _, e := t.Exec("INSERT INTO settings(key,value) VALUES (?, (SELECT COALESCE(MAX(id),0) FROM "+table+")) ON CONFLICT(key) DO UPDATE SET value=MAX(CAST(value AS INTEGER),CAST(excluded.value AS INTEGER))", table+"_sequence"); e != nil {
				return false, e
			}
		}
		_, e = t.Exec("UPDATE jobs SET state='failed', message='服务重启，任务中断' WHERE state='running'")
		return e == nil, e
	})
	return e
}
func getSetting(q querier, key, value string) (string, error) {
	var v string
	e := q.QueryRow("SELECT value FROM settings WHERE key=?", key).Scan(&v)
	if errors.Is(e, sql.ErrNoRows) {
		return value, nil
	}
	return v, e
}
func setSetting(q querier, key, value string) error {
	_, e := q.Exec("INSERT INTO settings(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", key, value)
	return e
}
func nextID(q querier, table string) (int64, error) {
	var id int64
	e := q.QueryRow("UPDATE settings SET value=CAST(value AS INTEGER)+1 WHERE key=? RETURNING CAST(value AS INTEGER)", table+"_sequence").Scan(&id)
	return id, e
}
func remember(q querier, link, title string, now int64) error {
	i, e := nextID(q, "link_history")
	if e != nil {
		return e
	}
	_, e = q.Exec(`INSERT INTO link_history(id,url,title,last_used) VALUES (?,?,?,?)
 ON CONFLICT(url) DO UPDATE SET title=COALESCE(NULLIF(excluded.title,''),link_history.title),
 last_used=MAX(excluded.last_used,link_history.last_used)`, i, link, title, now)
	return e
}

type job struct {
	ID        int64  `json:"id"`
	URL       string `json:"url"`
	Format    string `json:"format"`
	Created   int64  `json:"created"`
	State     string `json:"state"`
	Message   string `json:"message"`
	Directory string `json:"directory"`
	Title     string `json:"title"`
	Alias     string `json:"alias"`
	Log       string `json:"-"`
	Tracks    string `json:"-"`
	Manifest  string `json:"-"`
}

const jobFields = "id,url,format,created,state,message,directory,title,log,tracks,overwrite_files"

func scanJob(r scanner) (job, error) {
	var j job
	e := r.Scan(&j.ID, &j.URL, &j.Format, &j.Created, &j.State, &j.Message, &j.Directory, &j.Title, &j.Log, &j.Tracks, &j.Manifest)
	return j, e
}
func (s *server) jobByID(i int64) (job, error) {
	return scanJob(s.db.QueryRow("SELECT "+jobFields+" FROM jobs WHERE id=?", i))
}
func (s *server) listJobs() ([]job, error) {
	return query(s.db, func(r scanner) (job, error) {
		var j job
		e := r.Scan(&j.ID, &j.URL, &j.Format, &j.Created, &j.State, &j.Message, &j.Directory, &j.Title, &j.Alias)
		return j, e
	}, `SELECT jobs.id,jobs.url,format,created,state,message,COALESCE(NULLIF(directory,''),?),
 COALESCE(NULLIF(jobs.title,''),link_history.title,''),COALESCE(alias,'')
 FROM jobs LEFT JOIN link_history ON jobs.url=link_history.url ORDER BY jobs.id DESC LIMIT 100`, s.music)
}

type historyItem struct {
	ID       int64  `json:"id"`
	URL      string `json:"url"`
	Title    string `json:"title"`
	Alias    string `json:"alias"`
	LastUsed int64  `json:"last_used"`
}

func history(q querier) ([]historyItem, error) {
	return query(q, func(r scanner) (historyItem, error) {
		var v historyItem
		e := r.Scan(&v.ID, &v.URL, &v.Title, &v.Alias, &v.LastUsed)
		return v, e
	}, "SELECT id,url,title,alias,last_used FROM link_history ORDER BY last_used DESC,id DESC")
}
func (s *server) history() ([]historyItem, error) { return history(s.db) }
func isTerminal(state string) bool {
	return state == "completed" || state == "failed" || state == "cancelled"
}
func audioFormat(f string) bool { return f == "alac" || f == "aac" || f == "atmos" }
func (s *server) defaults(q querier) (string, string, error) {
	d, e := getSetting(q, "download_directory", s.music)
	if e != nil {
		return "", "", e
	}
	f, e := getSetting(q, "download_format", "alac")
	if !audioFormat(f) {
		f = "alac"
	}
	return d, f, e
}
func under(root, path string) bool {
	rel, e := filepath.Rel(root, path)
	return root != "" && e == nil && rel != ".." && !strings.HasPrefix(rel, ".."+string(os.PathSeparator))
}

func (s *server) storage(dir string, write bool) bool {
	if !filepath.IsAbs(dir) {
		return false
	}
	if !s.desktop && s.mountSource != "" {
		return s.linuxStorage(dir, write)
	}
	st, err := os.Stat(dir)
	return err == nil && st.IsDir() && localAccess(dir, write)
}
func (s *server) saveDirectory(raw string) (string, error) {
	if raw == "" || len(raw) > 4096 || strings.IndexFunc(raw, unicode.IsControl) >= 0 {
		return "", bad("请输入一行有效的下载目录。")
	}
	p := strings.TrimSpace(raw)
	if strings.HasPrefix(p, "~/") {
		h, _ := os.UserHomeDir()
		p = filepath.Join(h, p[2:])
	}
	if !filepath.IsAbs(p) {
		return "", bad("请输入服务器上的绝对路径，或以 ~/ 开头的路径。")
	}
	path, e := filepath.EvalSymlinks(filepath.Clean(p))
	if e != nil || !s.storage(path, true) || (!s.desktop && under(s.music, p) && !under(s.music, path)) {
		if s.desktop {
			return "", bad("这个文件夹不存在或不可写，请选择其他目录。")
		}
		return "", bad("目录不存在、不可写，或 NAS 没有正确挂载。")
	}
	if e = setSetting(s.db, "download_directory", path); e != nil {
		return "", e
	}
	s.notify()
	return path, nil
}
func (s *server) manage(kind string, in input) (object, error) {
	action := read[string](in, "action")
	i := read[int64](in, "id")
	if !read[bool](in, "confirm") || !(action == "clear" || action == "delete" || action == "dedupe") {
		return nil, bad("请确认要执行的清理操作。")
	}
	if action == "delete" && !validID(i) {
		return nil, bad("记录编号无效。")
	}
	if kind == "jobs" && action == "dedupe" {
		return s.dedupeJobs()
	}
	return tx(s.db, func(t *sql.Tx) (object, error) {
		var n int64
		var e error
		if kind == "jobs" {
			if action == "delete" {
				var state string
				err := t.QueryRow("SELECT state FROM jobs WHERE id=?", i).Scan(&state)
				if err != nil && !errors.Is(err, sql.ErrNoRows) {
					return nil, err
				}
				if state == "running" {
					return object{"removed": 0, "skipped": 1}, nil
				}
				n, e = changed(t.Exec("DELETE FROM jobs WHERE id=? AND state!='running'", i))
			} else {
				n, e = changed(t.Exec("DELETE FROM jobs WHERE state IN ('completed','failed','cancelled')"))
			}
			return object{"removed": n, "skipped": 0}, e
		}
		if action == "delete" {
			n, e = changed(t.Exec("DELETE FROM link_history WHERE id=?", i))
		} else if action == "clear" {
			n, e = changed(t.Exec("DELETE FROM link_history"))
		} else {
			all, err := history(t)
			if err != nil {
				return nil, err
			}
			by := map[string]historyItem{}
			for _, v := range all {
				key := catalogKey(v.URL)
				keep, ok := by[key]
				if !ok {
					by[key] = v
					continue
				}
				keep.Title = fallback(keep.Title, v.Title)
				keep.Alias = fallback(keep.Alias, v.Alias)
				by[key] = keep
				if _, e = t.Exec("UPDATE link_history SET title=?,alias=? WHERE id=?", keep.Title, keep.Alias, keep.ID); e != nil {
					return nil, e
				}
				if _, e = t.Exec("DELETE FROM link_history WHERE id=?", v.ID); e != nil {
					return nil, e
				}
				n++
			}
		}
		return object{"removed": n}, e
	})
}
func (s *server) groups(q querier) (map[[3]string][]job, error) {
	all, e := query(q, scanJob, "SELECT "+jobFields+" FROM jobs ORDER BY id")
	if e != nil {
		return nil, e
	}
	m := map[[3]string][]job{}
	for _, j := range all {
		k := [3]string{catalogKey(j.URL), j.Format, fallback(j.Directory, s.music)}
		m[k] = append(m[k], j)
	}
	return m, nil
}
func (s *server) dedupeJobs() (object, error) {
	sets, e := s.groups(s.db)
	if e != nil {
		return nil, e
	}
	keep := map[[3]string]int64{}
	for k, group := range sets {
		if len(group) < 2 {
			continue
		}
		var best [4]int
		var winner int64
		for _, j := range group {
			if j.State == "running" {
				winner = 0
				break
			}
			tracks := parseTracks(j.Tracks)
			score := [4]int{0, 0, 0, len(tracks)}
			if j.State == "queued" {
				score[1] = 1
			}
			if j.State == "completed" {
				score[2] = 1
			}
			if j.Format != "mv" && s.storage(k[2], false) {
				for _, t := range tracks {
					if t.State == "completed" && safeAudio(k[2], t.Path) != "" {
						score[0]++
					}
				}
			}
			if winner == 0 || better(score, best) {
				winner, best = j.ID, score
			}
		}
		if winner > 0 {
			keep[k] = winner
		}
	}
	return tx(s.db, func(q *sql.Tx) (object, error) {
		current, e := s.groups(q)
		if e != nil {
			return nil, e
		}
		var removed, skipped int
		for k, group := range current {
			if len(group) < 2 {
				continue
			}
			if keep[k] == 0 || !reflect.DeepEqual(group, sets[k]) {
				skipped += len(group) - 1
				continue
			}
			for _, v := range group {
				if v.ID != keep[k] {
					if _, e := q.Exec("DELETE FROM jobs WHERE id=? AND state!='running'", v.ID); e != nil {
						return nil, e
					}
					removed++
				}
			}
		}
		return object{"removed": removed, "skipped": skipped}, nil
	})
}
func better(a, b [4]int) bool {
	for i := range a {
		if a[i] != b[i] {
			return a[i] > b[i]
		}
	}
	return false
}
func epoch() int64 { return time.Now().Unix() }
