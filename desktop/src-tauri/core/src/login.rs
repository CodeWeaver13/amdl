//! Account switch using the existing private desktop login transport. The
//! temporary guest console (including possible terminal echo) is never logged.
use super::{App, Result, bad, conflict, device, lock, profile, string, token};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub struct Login {
    phase: &'static str,
    token: String,
    message: String,
    cancelled: bool,
    send_code: Option<mpsc::SyncSender<Zeroizing<String>>>,
}
impl Login {
    #[cfg(all(unix, test))]
    pub(crate) fn phase_for_test(&self) -> &str {
        self.phase
    }
    fn active(&self) -> bool {
        matches!(
            self.phase,
            "starting" | "password" | "verifying" | "code" | "activating" | "signing_out"
        )
    }
    pub fn switching(&self) -> bool {
        matches!(self.phase, "activating" | "signing_out")
    }
    fn set(&mut self, phase: &'static str, msg: impl Into<String>) {
        self.phase = phase;
        self.message = msg.into();
    }
    fn owns(&self, key: &str) -> bool {
        !key.is_empty() && bool::from(self.token.as_bytes().ct_eq(key.as_bytes()))
    }
    fn snapshot(&self, key: &str) -> Value {
        if !self.owns(key) {
            return json!({"phase":if self.active(){"busy"}else{"idle"}});
        }
        json!({"phase":self.phase,"message":self.message})
    }
}
fn take(input: &mut Value, key: &str) -> Zeroizing<String> {
    if let Value::String(value) = input[key].take() {
        Zeroizing::new(value)
    } else {
        Zeroizing::default()
    }
}
impl App {
    pub fn login_action(self: &Arc<Self>, input: &mut Value) -> Result<(StatusCode, Value)> {
        let key = string(input, "token").to_owned();
        let mut state = lock(&self.login);
        match string(input, "action") {
            "start" => {
                let pass = take(input, "password");
                let account = string(input, "account").trim().to_owned();
                if account.is_empty()
                    || account.len() > 254
                    || account
                        .chars()
                        .any(|c| c == ':' || c.is_control() || c.is_whitespace())
                {
                    return Err(bad("请输入有效的 Apple Music 邮箱或手机号。"));
                }
                if pass.is_empty() || pass.len() > 256 || pass.chars().any(char::is_control) {
                    return Err(bad("密码为空或包含控制字符。"));
                }
                if state.active() {
                    return Err(conflict("已有登录正在进行。"));
                }
                let (tx, rx) = mpsc::sync_channel(1);
                state.token = token()?;
                state.cancelled = false;
                state.send_code = Some(tx);
                state.set("starting", "正在启动登录环境…");
                let mut response = state.snapshot(&state.token);
                response["token"] = json!(state.token);
                self.spawn(move |app| {
                    let result = app.sign_in(&account, pass, rx);
                    let mut state = lock(&app.login);
                    state.send_code = None;
                    if state.cancelled {
                        state.set("cancelled", "已取消，原登录未改变。");
                    } else if let Err(err) = result {
                        state.set("error", err.to_string());
                    } else {
                        state.set("done", "登录成功，下载器已连接。");
                    }
                    app.control.wake();
                });
                return Ok((StatusCode::ACCEPTED, response));
            }
            "status" => {}
            "code" => {
                let code = take(input, "code");
                if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(bad("请输入 6 位验证码。"));
                }
                if !state.owns(&key) || state.phase != "code" || state.cancelled {
                    return Err(conflict("当前登录不在等待验证码。"));
                }
                state
                    .send_code
                    .as_ref()
                    .ok_or_else(|| conflict("登录已结束。"))?
                    .try_send(code)
                    .map_err(|_| conflict("验证码已提交。"))?;
                state.set("verifying", "正在验证验证码…");
            }
            "cancel" => {
                if !state.owns(&key) || !state.active() || state.switching() {
                    return Err(conflict("登录已结束或正在切换会话。"));
                }
                state.cancelled = true;
                state.message = "正在取消登录…".into();
            }
            _ => return Err(bad("未知的登录操作。")),
        }
        Ok((StatusCode::OK, state.snapshot(&key)))
    }
    pub fn logout(&self) -> Result<()> {
        {
            let mut login = lock(&self.login);
            if login.active() {
                return Err(conflict("登录状态正在切换，请稍候。"));
            }
            login.token.clear();
            login.set("signing_out", "");
        }
        let result = (|| {
            let dir = tempfile::Builder::new()
                .prefix("logout-")
                .tempdir_in(&self.profile.dir)?;
            let image = device::create_disk(&self.resources, dir.path())?;
            self.switch_guest(&image, false)
        })();
        lock(&self.login).set("idle", "");
        result
    }
    fn sign_in(
        &self,
        account: &str,
        password: Zeroizing<String>,
        codes: mpsc::Receiver<Zeroizing<String>>,
    ) -> Result<()> {
        let dir = tempfile::Builder::new()
            .prefix("login-")
            .tempdir_in(&self.profile.dir)?;
        let image = device::create_disk(&self.resources, dir.path())?;
        self.prompt(dir.path(), account, password, codes)?;
        {
            let mut state = lock(&self.login);
            if state.cancelled || self.control.stopped() {
                return Err(conflict("已取消。"));
            }
            state.set("activating", "正在切换登录会话…");
        }
        self.switch_guest(&image, true)?;
        if profile::save_bytes(&self.profile.dir.join("apple-account"), account.as_bytes()).is_err()
        {
            self.profile.log("账号提示无法保存在本机");
        }
        Ok(())
    }
    pub(crate) fn prompt(
        &self,
        dir: &Path,
        account: &str,
        mut password: Zeroizing<String>,
        codes: mpsc::Receiver<Zeroizing<String>>,
    ) -> Result<()> {
        let mut child = device::runtime_command(&self.resources, dir, None)?.spawn()?;
        let mut writer = child.stdin.take().expect("private login input");
        let mut reader = child.stdout.take().expect("private login output");
        let (tx, rx) = mpsc::sync_channel(8);
        thread::spawn(move || {
            let mut buf = Zeroizing::new([0u8; 4096]);
            while let Ok(n) = reader.read(&mut *buf) {
                if n == 0 || tx.send(Zeroizing::new(buf[..n].to_vec())).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(360);
        let abort = || self.control.stopped() || lock(&self.login).cancelled;
        let mut write_line = |value: &str| -> Result<()> {
            for byte in value
                .as_bytes()
                .iter()
                .copied()
                .chain(std::iter::once(b'\n'))
            {
                if abort() {
                    return Err(conflict("登录已取消。"));
                }
                writer.write_all(&[byte])?;
                if cfg!(windows) {
                    thread::sleep(Duration::from_millis(8));
                }
            }
            writer.flush()?;
            Ok(())
        };
        let mut sent = false;
        let mut success = false;
        let mut window = Zeroizing::new(Vec::new());
        let result = (|| -> Result<()> {
            while Instant::now() < deadline && !abort() {
                if let Ok(code) = codes.try_recv() {
                    write_line(&code)?;
                }
                let bytes = match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(bytes) => bytes,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        let exit = super::process::wait(&mut child, Duration::from_secs(8), abort)?;
                        if success && exit.success() {
                            return Ok(());
                        }
                        return Err(conflict(
                            "登录程序未完成，原登录未改变。请检查账号和验证码后重试。",
                        ));
                    }
                };
                window.extend_from_slice(&bytes);
                if window.len() > 12288 {
                    let offset = window.len() - 8192;
                    window.drain(..offset);
                }
                let mut consume = |text: &str| {
                    let bytes = text.as_bytes();
                    if let Some(start) = window.windows(bytes.len()).position(|v| v == bytes) {
                        window.drain(..start + bytes.len());
                        true
                    } else {
                        false
                    }
                };
                if !sent && consume("Apple Music 账号: ") {
                    write_line(account)?;
                    sent = true;
                }
                if sent && !password.is_empty() && consume("Apple Music 密码: ") {
                    write_line(&password)?;
                    password.zeroize();
                    lock(&self.login).set("password", "Apple Music 正在验证账号…");
                }
                if consume("2FA code:") {
                    lock(&self.login).set("code", "等待 Apple 双重认证验证码。");
                }
                if consume("Apple Music 登录程序已退出（0）") {
                    success = true;
                }
            }
            Err(conflict("登录超时或已取消。"))
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}
