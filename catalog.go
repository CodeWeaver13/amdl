// Build inside the pinned upstream amdl module so it can use its catalog client.
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"net/url"
	"os"
	"regexp"
	"strconv"
	"time"

	ampapi "amdl/internal/amp-api"
	"amdl/internal/download"
)

var (
	storefrontPattern = regexp.MustCompile("^[a-z]{2}$")
	artistIDPattern   = regexp.MustCompile("^[0-9]{1,20}$")
)

type entry struct {
	Name       string `json:"name"`
	URL        string `json:"url"`
	Date       string `json:"date,omitempty"`
	Artwork    string `json:"artwork,omitempty"`
	Background string `json:"background,omitempty"`
	Foreground string `json:"foreground,omitempty"`
}

type resourceList struct {
	Data []struct {
		ID         string `json:"id"`
		Attributes struct {
			Name        string `json:"name"`
			ArtistName  string `json:"artistName"`
			URL         string `json:"url"`
			ReleaseDate string `json:"releaseDate"`
			Artwork     struct {
				URL        string `json:"url"`
				Background string `json:"bgColor"`
				Foreground string `json:"textColor1"`
			} `json:"artwork"`
		} `json:"attributes"`
	} `json:"data"`
	Next string `json:"next"`
}

const catalogPageSize = 100

func catalog(path, token string) (resourceList, error) {
	response, err := download.GetWithHeaders("https://amp-api.music.apple.com"+path, map[string]string{
		"Authorization": "Bearer " + token,
		"Origin":        "https://music.apple.com",
		"User-Agent":    "Mozilla/5.0",
	})
	var result resourceList
	if err != nil {
		return result, err
	}
	defer response.Body.Close()
	if response.StatusCode != 200 {
		return result, fmt.Errorf("Apple Music catalog returned HTTP %d", response.StatusCode)
	}
	err = json.NewDecoder(io.LimitReader(response.Body, 4<<20)).Decode(&result)
	return result, err
}

func artistAlbums(storefront, id, token string) (any, error) {
	path := "/v1/catalog/" + storefront + "/artists/" + id
	result := struct {
		Artist entry   `json:"artist"`
		Albums []entry `json:"albums"`
	}{Albums: []entry{}}
	artist, err := catalog(path, token)
	if err != nil {
		return nil, err
	}
	if len(artist.Data) == 0 {
		return nil, fmt.Errorf("artist not found")
	}
	a := artist.Data[0].Attributes
	result.Artist = entry{Name: a.Name, URL: a.URL, Artwork: a.Artwork.URL,
		Background: a.Artwork.Background, Foreground: a.Artwork.Foreground}

	seen := make(map[string]bool)
	for offset := 0; ; {
		page, err := catalog(fmt.Sprintf("%s/albums?limit=%d&offset=%d", path, catalogPageSize, offset), token)
		if err != nil {
			return nil, err
		}
		for _, album := range page.Data {
			a := album.Attributes
			key := album.ID
			if key == "" {
				key = a.URL
			}
			if a.URL == "" || a.Name == "" || seen[key] {
				continue
			}
			seen[key] = true
			result.Albums = append(result.Albums, entry{
				Name: a.Name, URL: a.URL, Date: releaseDate(a.ReleaseDate), Artwork: a.Artwork.URL,
				Background: a.Artwork.Background, Foreground: a.Artwork.Foreground,
			})
		}
		if page.Next == "" {
			break
		}
		next, err := url.Parse(page.Next)
		if err != nil {
			return nil, fmt.Errorf("invalid next page in artist catalog: %w", err)
		}
		value, err := strconv.Atoi(next.Query().Get("offset"))
		if err != nil || value <= offset {
			return nil, fmt.Errorf("artist catalog did not advance to the next page")
		}
		offset = value
	}
	return result, nil
}

func releaseDate(value string) string {
	for _, layout := range []string{"2006-01-02", "2006-01", "2006"} {
		if parsed, err := time.Parse(layout, value); err == nil && parsed.Format(layout) == value {
			return value
		}
	}
	return ""
}

func searchArtists(storefront, term, token string) ([]entry, error) {
	result, err := ampapi.Search(storefront, term, "artists", "", token, 12, 0)
	if err != nil {
		return nil, err
	}
	artists := []entry{}
	if result.Results.Artists != nil {
		for _, item := range result.Results.Artists.Data {
			a := item.Attributes
			if a.URL != "" && a.Name != "" {
				artists = append(artists, entry{Name: a.Name, URL: a.URL})
			}
		}
	}
	return artists, nil
}

func run(args []string) error {
	if len(args) == 1 && args[0] == "--self-test" {
		fmt.Println("amdl-web-catalog ok")
		return nil
	}
	if len(args) == 0 || (args[0] != "plan" && (len(args) < 3 || !storefrontPattern.MatchString(args[1]))) {
		return fmt.Errorf("invalid catalog request")
	}
	download.Client.Timeout = 7 * time.Second
	token, err := ampapi.GetToken()
	if err != nil {
		return err
	}
	if token == "" {
		return fmt.Errorf("Apple Music catalog token unavailable")
	}
	var value any
	switch args[0] {
	case "plan":
		value, err = planBatch(token)
	case "search":
		value, err = searchArtists(args[1], args[2], token)
	case "artist":
		if len(args) != 3 || !artistIDPattern.MatchString(args[2]) {
			return fmt.Errorf("invalid artist ID")
		}
		value, err = artistAlbums(args[1], args[2], token)
	default:
		return fmt.Errorf("unknown catalog operation")
	}
	if err != nil {
		return err
	}
	return json.NewEncoder(os.Stdout).Encode(value)
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
