package main

import (
	"log"
	"os"
	"path/filepath"
)

func desktopLogPath(state string) string {
	return filepath.Join(state, "logs")
}

func logDesktopToFile(state string) error {
	dir := desktopLogPath(state)
	if err := os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	file, err := os.OpenFile(filepath.Join(dir, "amdl-studio.log"), os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0600)
	if err == nil {
		// The desktop sidecar owns this file until the process exits, including
		// when main logs a fatal startup error after run returns.
		log.SetOutput(file)
	}
	return err
}
