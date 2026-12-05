package main

import (
	"fmt"
	"os/exec"
)

func legacyLogin(*exec.Cmd) (loginTransport, error) {
	return loginTransport{}, fmt.Errorf("Windows 需要桌面登录环境")
}
