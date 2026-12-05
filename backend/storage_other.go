//go:build darwin || windows

package main

func (s *server) linuxStorage(string, bool) bool { return false }
