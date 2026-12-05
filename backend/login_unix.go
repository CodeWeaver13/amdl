//go:build linux || darwin

package main

import (
	"github.com/creack/pty"
	"golang.org/x/term"
	"os/exec"
)

func legacyLogin(cmd *exec.Cmd) (loginTransport, error) {
	f, e := pty.Start(cmd)
	if e != nil {
		return loginTransport{}, e
	}
	if _, e = term.MakeRaw(int(f.Fd())); e != nil {
		_ = killChild(cmd)
		_ = cmd.Wait()
		_ = f.Close()
		return loginTransport{}, e
	}
	done := make(chan error, 1)
	go func() { done <- cmd.Wait() }()
	return loginTransport{r: f, w: f, done: done, close: func() { _ = f.Close() }, kill: func() { _ = killChild(cmd) }}, nil
}
