package main

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
	"regexp"

	ampapi "amdl/internal/amp-api"
	"golang.org/x/sync/errgroup"
)

type trackRequest struct {
	Storefront string `json:"storefront"`
	Kind       string `json:"kind"`
	ID         string `json:"id"`
	TrackID    string `json:"track_id"`
}

type plannedTrack struct {
	ID          string `json:"id"`
	Number      int    `json:"number"`
	Name        string `json:"name"`
	Artist      string `json:"artist,omitempty"`
	ISRC        string `json:"isrc,omitempty"`
	Disc        int    `json:"disc,omitempty"`
	TrackNumber int    `json:"track_number,omitempty"`
	Duration    int    `json:"duration,omitempty"`
}

type albumInfo struct {
	entry
	Artist string `json:"artist"`
	Genre  string `json:"genre,omitempty"`
}

type trackPlan struct {
	Title  string         `json:"title"`
	Tracks []plannedTrack `json:"tracks"`
	Album  *albumInfo     `json:"album,omitempty"`
}

var playlistID = regexp.MustCompile("^pl\\.[A-Za-z0-9.-]+$")

func tracksFrom(resources []ampapi.TrackRespData, selectedID string) []plannedTrack {
	tracks := make([]plannedTrack, 0, len(resources))
	for i, track := range resources {
		if selectedID == "" || selectedID == track.ID {
			a := track.Attributes
			tracks = append(tracks, plannedTrack{
				ID: track.ID, Number: i + 1, Name: a.Name, Artist: a.ArtistName, ISRC: a.Isrc,
				Disc: a.DiscNumber, TrackNumber: a.TrackNumber, Duration: a.DurationInMillis,
			})
		}
	}
	return tracks
}

func planTracks(request trackRequest, token string) (trackPlan, error) {
	if !storefrontPattern.MatchString(request.Storefront) {
		return trackPlan{}, fmt.Errorf("invalid storefront")
	}
	id := request.ID
	if request.Kind == "playlist" {
		if !playlistID.MatchString(id) {
			return trackPlan{}, fmt.Errorf("invalid playlist ID")
		}
	} else if !artistIDPattern.MatchString(id) {
		return trackPlan{}, fmt.Errorf("invalid item ID")
	}

	switch request.Kind {
	case "album":
		result, err := ampapi.GetAlbumResp(request.Storefront, id, "", token)
		if err != nil {
			return trackPlan{}, err
		}
		if len(result.Data) > 0 {
			album := result.Data[0]
			tracks := tracksFrom(album.Relationships.Tracks.Data, request.TrackID)
			title := album.Attributes.Name
			if request.TrackID != "" && len(tracks) == 1 {
				title = tracks[0].Name
			}
			a := album.Attributes
			info := albumInfo{
				entry: entry{Name: a.Name, URL: a.URL, Date: releaseDate(a.ReleaseDate), Artwork: a.Artwork.URL,
					Background: a.Artwork.BgColor, Foreground: a.Artwork.TextColor1},
				Artist: a.ArtistName,
			}
			if len(a.GenreNames) > 0 {
				info.Genre = a.GenreNames[0]
			}
			return trackPlan{Title: title, Tracks: tracks, Album: &info}, nil
		}
	case "playlist":
		result, err := ampapi.GetPlaylistResp(request.Storefront, id, "", token)
		if err != nil {
			return trackPlan{}, err
		}
		if len(result.Data) > 0 {
			playlist := result.Data[0]
			return trackPlan{Title: playlist.Attributes.Name, Tracks: tracksFrom(playlist.Relationships.Tracks.Data, "")}, nil
		}
	case "song", "music-video":
		path := fmt.Sprintf("/v1/catalog/%s/%ss/%s", request.Storefront, request.Kind, id)
		result, err := catalog(path, token)
		if err != nil {
			return trackPlan{}, err
		}
		if len(result.Data) > 0 {
			item := result.Data[0]
			return trackPlan{
				Title:  item.Attributes.Name,
				Tracks: []plannedTrack{{ID: item.ID, Number: 1, Name: item.Attributes.Name, Artist: item.Attributes.ArtistName}},
			}, nil
		}
	}
	return trackPlan{}, fmt.Errorf("no tracks for this link")
}

func planBatch(token string) ([]trackPlan, error) {
	var requests []trackRequest
	if err := json.NewDecoder(io.LimitReader(os.Stdin, 16384)).Decode(&requests); err != nil {
		return nil, err
	}
	if len(requests) == 0 || len(requests) > 12 {
		return nil, fmt.Errorf("invalid number of download items")
	}
	plans := make([]trackPlan, len(requests))
	var group errgroup.Group
	group.SetLimit(4)
	for i, request := range requests {
		group.Go(func() error {
			plan, err := planTracks(request, token)
			if err != nil {
				return fmt.Errorf("item %d: %w", i+1, err)
			}
			if len(plan.Tracks) == 0 {
				return fmt.Errorf("item %d: no catalog tracks", i+1)
			}
			plans[i] = plan
			return nil
		})
	}
	return plans, group.Wait()
}
