package main

import (
	"compress/gzip"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

type desktopWrapper struct{ app, state, hostPort string }

func (s *server) downloadFolder(in input) (string, error) {
	var dir string
	if value, present := in["job"]; present {
		var jobID int64
		if json.Unmarshal(value, &jobID) != nil || !validID(jobID) {
			return "", bad("无效的下载任务。")
		}
		job, err := s.jobByID(jobID)
		if errors.Is(err, sql.ErrNoRows) {
			return "", missing("这项下载任务已不存在。")
		}
		if err != nil {
			return "", err
		}
		dir = job.Directory
	} else {
		var err error
		dir, _, err = s.defaults(s.db)
		if err != nil {
			return "", err
		}
	}
	if dir == "" {
		return "", bad("还没有下载目录，请先在设置中选择文件夹。")
	}
	if !s.storage(dir, false) {
		return "", bad("下载目录不存在或无法访问。")
	}
	return dir, nil
}

// QEMU builds its own config path from argv[0] using forward slashes.
// Windows verbatim paths cannot be used with that suffix.
func windowsQEMUPath(path string) string {
	rest, ok := strings.CutPrefix(path, "\\\\?\\")
	if !ok {
		return path
	}
	if len(rest) >= 4 && strings.EqualFold(rest[:4], "UNC\\") {
		return "\\\\" + rest[4:]
	}
	if len(rest) >= 3 && rest[1] == ':' && rest[2] == '\\' &&
		(rest[0] >= 'A' && rest[0] <= 'Z' || rest[0] >= 'a' && rest[0] <= 'z') {
		return rest
	}
	// Volume GUIDs and device namespaces do not have a DOS path spelling.
	return path
}

func qemuHostPath(path string) string {
	if runtime.GOOS == "windows" {
		return windowsQEMUPath(path)
	}
	return path
}

func (d *desktopWrapper) qemu() (program, bundled string) {
	bundled = qemuHostPath(filepath.Join(d.app, "wrapper", "qemu"))
	candidates := []string{os.Getenv("AMDL_QEMU"), executablePath(filepath.Join(bundled, "bin"), "qemu-system-x86_64"),
		executablePath(bundled, "qemu-system-x86_64"), executablePath(filepath.Join(bundled, "usr", "bin"), "qemu-system-x86_64")}
	if path, err := exec.LookPath(filepath.Base(executablePath("", "qemu-system-x86_64"))); err == nil {
		candidates = append(candidates, path)
	}
	switch runtime.GOOS {
	case "darwin":
		candidates = append(candidates, "/opt/homebrew/bin/qemu-system-x86_64", "/usr/local/bin/qemu-system-x86_64")
	case "windows":
		if p := os.Getenv("ProgramFiles"); p != "" {
			candidates = append(candidates, filepath.Join(p, "qemu", "qemu-system-x86_64.exe"))
		}
	}
	for _, p := range candidates {
		p = qemuHostPath(p)
		if p != "" && executable(p) {
			if !under(bundled, p) {
				bundled = ""
			}
			return p, bundled
		}
	}
	return "", ""
}

func (d *desktopWrapper) command(dir, mode string) (*exec.Cmd, error) {
	program, bundled := d.qemu()
	if program == "" {
		return nil, fmt.Errorf("找不到 QEMU（qemu-system-x86_64）")
	}
	guest := qemuHostPath(filepath.Join(d.app, "wrapper"))
	forward := ""
	args := []string{"-machine", "pc,accel=tcg", "-cpu", "max", "-smp", "2", "-m", "512",
		"-kernel", filepath.Join(guest, "vmlinuz"), "-initrd", filepath.Join(guest, "wrapper-initramfs.cpio.gz"),
		"-append", "console=ttyS0 quiet rdinit=/init amdl_mode=" + mode, "-nodefaults", "-display", "none", "-monitor", "none", "-no-reboot"}
	if mode == "serve" {
		forward = ",hostfwd=tcp:127.0.0.1:" + d.hostPort + "-:8080"
		args = append(args, "-serial", "null")
	} else {
		args = append(args, "-serial", "stdio")
	}
	env := os.Environ()
	if bundled != "" {
		if runtime.GOOS == "linux" {
			lib := filepath.Join(bundled, "usr/lib/x86_64-linux-gnu")
			share := filepath.Join(bundled, "usr/share/qemu")
			if st, e := os.Stat(share); e == nil && st.IsDir() {
				args = append(args, "-L", share, "-bios", filepath.Join(bundled, "usr/share/seabios/bios-256k.bin"))
				env = append(env, "LD_LIBRARY_PATH="+lib, "QEMU_MODULE_DIR="+filepath.Join(lib, "qemu"))
			}
		}
		if share := filepath.Join(bundled, "share"); runtime.GOOS != "linux" {
			if st, e := os.Stat(share); e == nil && st.IsDir() {
				args = append(args, "-L", share)
			}
		}
	}
	// QEMU's Windows block driver may fail opening an absolute path with
	// Unicode characters. CreateProcess itself accepts a Unicode directory.
	drive := encoded(object{"driver": "raw", "node-name": "amdl-disk", "file": object{"driver": "file", "filename": "wrapper-data.img"}})
	args = append(args, "-netdev", "user,id=amdl-net"+forward, "-device", "e1000,netdev=amdl-net,romfile=",
		"-blockdev", drive, "-device", "virtio-blk-pci,drive=amdl-disk")
	cmd := exec.Command(program, args...)
	cmd.Dir = dir
	cmd.Env = env
	configureChild(cmd)
	return cmd, nil
}

func desktopChannel(cmd *exec.Cmd, kind string) (*net.TCPListener, error) {
	// QEMU connects to the supervisor instead of exposing a control listener.
	// In particular, Windows QEMU does not read commands from a stdio pipe.
	listener, err := net.ListenTCP("tcp4", &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if err != nil {
		return nil, err
	}
	cmd.Args = append(cmd.Args, kind, "tcp:"+listener.Addr().String()+",server=off")
	return listener, nil
}

func acceptDesktopChannel(listener *net.TCPListener) (net.Conn, error) {
	if err := listener.SetDeadline(time.Now().Add(time.Second)); err != nil {
		return nil, err
	}
	return listener.AcceptTCP()
}

func (w *wrapperService) createDisk(dir string) (string, error) {
	if w.desktop == nil {
		return createWrapperDisk(dir)
	}
	seed, e := os.Open(filepath.Join(w.desktop.app, "wrapper", "blank-data.img.gz"))
	if e != nil {
		return "", e
	}
	defer seed.Close()
	reader, e := gzip.NewReader(seed)
	if e != nil {
		return "", e
	}
	defer reader.Close()
	image := filepath.Join(dir, "wrapper-data.img")
	f, e := os.OpenFile(image, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if e != nil {
		return "", e
	}
	// Retain the guest filesystem's sparse blocks on supported disks.
	buf := make([]byte, 64<<10)
	const diskSize = 128 << 20
	var offset int64
	for offset < diskSize {
		n, err := io.ReadFull(reader, buf)
		if err != nil {
			f.Close()
			return "", err
		}
		nonzero := false
		for _, b := range buf[:n] {
			if b != 0 {
				nonzero = true
				break
			}
		}
		if nonzero {
			if _, e = f.WriteAt(buf[:n], offset); e != nil {
				f.Close()
				return "", e
			}
		}
		offset += int64(n)
	}
	if n, err := reader.Read(buf[:1]); n != 0 || err != io.EOF {
		f.Close()
		return "", fmt.Errorf("invalid blank wrapper disk length")
	}
	e = f.Truncate(diskSize)
	closeErr := f.Close()
	if e != nil {
		return "", e
	}
	return image, closeErr
}

type loginTransport struct {
	r     io.Reader
	w     io.Writer
	done  <-chan error
	close func()
	kill  func()
}

func nativeLogin(cmd *exec.Cmd) (loginTransport, error) {
	out, childOut, e := os.Pipe()
	if e != nil {
		return loginTransport{}, e
	}
	in, e := cmd.StdinPipe()
	if e != nil {
		out.Close()
		childOut.Close()
		return loginTransport{}, e
	}
	cmd.Stdout = childOut
	// QEMU stderr is separate from the private guest serial console. The
	// serial stream can echo credentials and is never copied to a log.
	cmd.Stderr = log.Writer()
	if e = cmd.Start(); e != nil {
		out.Close()
		childOut.Close()
		in.Close()
		return loginTransport{}, e
	}
	childOut.Close()
	done := make(chan error, 1)
	go func() { done <- cmd.Wait() }()
	return loginTransport{r: out, w: in, done: done, close: func() { out.Close(); in.Close() }, kill: func() { _ = killChild(cmd) }}, nil
}

func (w *wrapperService) locateLogin(dir string) (loginTransport, error) {
	if w.desktop != nil {
		cmd, e := w.desktop.command(dir, "login")
		if e != nil {
			return loginTransport{}, e
		}
		return nativeLogin(cmd)
	}
	cmd := exec.Command("/bin/bash", w.script, "login")
	cmd.Env = append(os.Environ(), "AMDL_STATE="+dir)
	return legacyLogin(cmd)
}
