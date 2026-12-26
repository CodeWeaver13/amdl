const form = document.querySelector("#job-form");
if (window.__AMDL_DESKTOP__ === true) {
  document.title = "AMDL Studio";
  document.querySelector(".wordmark span").textContent = "AMDL Studio";
  document.querySelector(".wordmark").setAttribute("aria-label", "AMDL Studio 首页");
  document.querySelector("#main-nav").setAttribute("aria-label", "AMDL Studio");
}
const links = document.querySelector("#links");
const formMessage = document.querySelector("#form-message");
const list = document.querySelector("#jobs");
const openDownloads = document.querySelector("#open-downloads");
const desktopOpenError = document.querySelector("#desktop-open-error");
const sourceNav = document.querySelector("#source-nav");
const sourceView = document.querySelector("#source-view");
const sourceEmpty = document.querySelector("#source-empty");
const sourceBrowser = document.querySelector("#source-browser");
const sourceBack = document.querySelector("#source-back");
let sourceURL = "";
let sourceReturn = {hash: "#artist", scroll: 0};
let restoreScroll = null;
let sourceFrame = 0;
let sourceLayout = "";
let sourceUpdate = Promise.resolve();
const artistQuery = document.querySelector("#artist-query");
const artistForm = document.querySelector("#artist-form");
const artistMessage = document.querySelector("#artist-message");
const artistResults = document.querySelector("#artist-results");
const catalogResults = document.querySelector("#catalog-results");
const catalogMessage = document.querySelector("#catalog-message");
const artistBrowse = document.querySelector("#artist-browse");
const searchPanel = document.querySelector("#search-panel");
const latestRelease = document.querySelector("#latest-release");
const latestItem = document.querySelector("#latest-item");
const recentReleases = document.querySelector("#recent-releases");
const recentReleaseList = document.querySelector("#recent-release-list");
const detailContent = document.querySelector("#detail-content");
const detailSource = document.querySelector("#detail-source");
const detailMessage = document.querySelector("#detail-message");
const albumControls = document.querySelector("#album-controls");
const albumOrder = document.querySelector("#album-order");
const albumPageSize = document.querySelector("#album-page-size");
const albumPager = document.querySelector("#album-pagination");
const albumPageInput = document.querySelector("#album-page");
const albumPrev = document.querySelector("#album-prev");
const albumNext = document.querySelector("#album-next");
const viewButtons = document.querySelectorAll("[data-album-view]");
const historyFilter = document.querySelector("#history-search");
const historyResults = document.querySelector("#history-results");
const historyMessage = document.querySelector("#history-message");
const aliasDialog = document.querySelector("#alias-dialog");
const aliasForm = document.querySelector("#alias-form");
const aliasInput = document.querySelector("#alias-input");
const aliasMessage = document.querySelector("#alias-message");
const settingsDialog = document.querySelector("#settings-dialog");
const recordsDialog = document.querySelector("#records-dialog");
const recordsForm = document.querySelector("#records-form");
const recordsConfirm = document.querySelector("#records-confirm");
const recordsError = document.querySelector("#records-dialog-error");
const overwriteDialog = document.querySelector("#overwrite-dialog");
const directoryForm = document.querySelector("#directory-form");
const directoryInput = document.querySelector("#directory-input");
const directoryPicker = document.querySelector("#choose-local-directory");
const directoryReset = document.querySelector("#reset-directory");
const userdataCard = document.querySelector("#desktop-userdata");
const userdataError = document.querySelector("#userdata-message");
const userdataMigration = document.querySelector("#userdata-migration");
const userdataForm = document.querySelector("#change-userdata-form");
const userdataInput = document.querySelector("#userdata-input");
const changeUserdata = document.querySelector("#change-userdata");
const directoryMessage = document.querySelector("#directory-message");
const formatPanel = document.querySelector("#format-panel");
const formatOptions = document.querySelector("#format-options");
const formatMessage = document.querySelector("#format-message");
const settingsTabs = document.querySelectorAll("[data-settings-tab]");
const loginPanel = document.querySelector("#login-panel");
const updatePanel = document.querySelector("#update-panel");
const updateCheck = document.querySelector("#check-update");
const updateInstall = document.querySelector("#install-update");
const updateMessage = document.querySelector("#update-message");
const studioRelease = document.querySelector("#studio-release");
const studioCheck = document.querySelector("#studio-check");
const studioAuto = document.querySelector("#studio-auto");
const studioMessage = document.querySelector("#studio-message");
const studioProgress = document.querySelector("#studio-progress");
let studioTimer;
let studioRequest = 0;
if (window.__AMDL_DESKTOP__ === true) {
  document.querySelector('[data-settings-tab="update"]').textContent = "软件更新";
  document.querySelector("#engine-heading").hidden = false;
}
let updateTimer;
let updateRequest = 0;
let updateVersion = "";
const loginForm = document.querySelector("#login-form");
const loginAccount = document.querySelector("#login-account");
const loginPassword = document.querySelector("#login-password");
const loginCodeForm = document.querySelector("#login-code-form");
const loginCode = document.querySelector("#login-code");
const loginCancel = document.querySelector("#cancel-login");
const loginMessage = document.querySelector("#login-message");
const showLogin = document.querySelector("#show-login");
const showLogout = document.querySelector("#show-logout");
const openRuntimeLogs = document.querySelector("#open-runtime-logs");
const runtimeLogsMessage = document.querySelector("#runtime-logs-message");
const logoutConfirm = document.querySelector("#logout-confirm");
const confirmLogout = document.querySelector("#confirm-logout");
const audio = document.querySelector("#local-audio");
const playerPlay = document.querySelector("#player-play");
const playerPrev = document.querySelector("#player-prev");
const playerNext = document.querySelector("#player-next");
const playerVolume = document.querySelector("#player-volume");
const volumePanel = document.querySelector("#volume-panel");
const volumeRange = document.querySelector("#volume-range");
const volumeValue = document.querySelector("#volume-value");
const volumeMute = document.querySelector("#volume-mute");
const playerSeek = document.querySelector("#player-seek");
const formats = { alac: "ALAC", aac: "AAC", atmos: "Dolby Atmos", mv: "MV" };
const states = {
  queued: ["等待中", "warn"],
  running: ["下载中", "ok"],
  completed: ["已完成", "ok"],
  failed: ["失败", "warn"],
  cancelled: ["已取消", "neutral"],
};
let filter = "all";
let jobs = [];
let previous = "";
let historyEntries = [];
let editing = null;
let artistAlbums = [];
let orderedAlbums = [];
let albumPage = 1;
let albumView = "grid";
const knownJobs = new Set();
const expandedJobs = new Set();
const pendingAlbums = new Set();
let catalogBusy = false;
let hasArtist = false;
let activeArtist = null;
let selectedAlbum = {url: "", data: null};
let directory = "";
let defaultDirectory = "";
let desktopDirectory = false;
let wrapperSetup = "";
let preferredFormat = "alac";
let formatSave = null;
let formatRevision = 0;
let loginToken = "";
let loginPhase = "idle";
let loginTimer = null;
let loginRequested = false;
let signedIn = false;
let signingOut = false;
let playback = [];
let playingIndex = -1;
let playbackMessage = "";
let pendingRecordAction = null;
try { loginToken = sessionStorage.getItem("amdl-login-attempt") || ""; } catch {}

function state(id, text, kind) {
  const node = document.getElementById(id);
  (node.querySelector("span:last-child") || node).textContent = text;
  node.dataset.state = kind;
}

async function request(url, options) {
  const response = await fetch(url, options);
  const body = await response.json();
  if (!response.ok) throw new Error(body.error || "与服务的连接失败。");
  return body;
}

function post(url, data) {
  return request(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(data),
  });
}

let desktopOpenTimer;
function showDesktopOpenError(message) {
  clearTimeout(desktopOpenTimer);
  desktopOpenError.textContent = message || "";
  desktopOpenError.hidden = !message;
  if (message) desktopOpenTimer = setTimeout(() => showDesktopOpenError(""), 6000);
}
async function desktopOpen(action, data) {
  showDesktopOpenError("");
  try {
    await post("/api/desktop/" + action, data);
  } catch (error) {
    showDesktopOpenError(error.message);
  }
}
if (window.__AMDL_DESKTOP__ === true) {
  openDownloads.hidden = false;
  sourceNav.hidden = false;
  openDownloads.addEventListener("click", () => desktopOpen("open-downloads", {}));
  window.addEventListener("amdl-desktop-open-error", ({detail}) => showDesktopOpenError(detail));
  document.addEventListener("click", event => {
    const link = event.target.closest("a[data-apple-source][href]");
    if (!link || event.defaultPrevented) return;
    event.preventDefault();
    sourceURL = link.href;
    sourceEmpty.textContent = "正在加载 Apple Music 来源页…";
    sourceBrowser.disabled = false;
    if (location.hash !== "#source") {
      sourceReturn = {hash: location.hash || "#artist", scroll: window.scrollY};
      location.hash = "#source";
    } else {
      layoutSource();
    }
  });
  sourceNav.addEventListener("click", () => {
    if (location.hash !== "#source") {
      sourceReturn = {hash: location.hash || "#artist", scroll: window.scrollY};
    }
  });
  sourceBack.addEventListener("click", () => {
    restoreScroll = sourceReturn.scroll;
    location.hash = sourceReturn.hash;
  });
  sourceBrowser.addEventListener("click", () => desktopOpen("open-source", {url: sourceURL}));
  new ResizeObserver(layoutSource).observe(sourceView);
  const observer = new MutationObserver(layoutSource);
  observer.observe(settingsDialog, {attributes: true, attributeFilter: ["open"]});
  observer.observe(document.querySelector("#nav-toggle"), {attributes: true, attributeFilter: ["aria-expanded"]});
  window.addEventListener("resize", layoutSource);
}

function layoutSource() {
  if (window.__AMDL_DESKTOP__ !== true || sourceFrame) return;
  sourceFrame = requestAnimationFrame(() => {
    sourceFrame = 0;
    const rect = sourceView.getBoundingClientRect();
    const menuOpen = matchMedia("(max-width: 680px)").matches &&
      document.querySelector("#nav-toggle").getAttribute("aria-expanded") === "true";
    const visible = location.hash === "#source" && !!sourceURL && !settingsDialog.open &&
      !menuOpen && rect.width > 0 && rect.height > 0 && rect.top >= 0;
    const data = visible ? {visible: true, url: sourceURL,
      bounds: [rect.left, rect.top, rect.width, rect.height].map(value => Math.round(value * devicePixelRatio))}
      : {visible: false};
    const key = JSON.stringify(data);
    if (key === sourceLayout) return;
    sourceLayout = key;
    sourceUpdate = sourceUpdate.then(() => key === sourceLayout ? desktopOpen("source-pane", data) : undefined);
  });
}

async function refreshStatus() {
  const revision = formatRevision;
  try {
    const data = await request("/api/status");
    desktopDirectory = data.desktop === true;
    if (desktopDirectory) {
      const button = document.querySelector("#open-settings");
      button.classList.toggle("has-update", Boolean(data.studio_pending));
      button.title = data.studio_pending ? "Studio " + data.studio_pending + " 将在退出时安装" : "";
    }
    openRuntimeLogs.hidden = !desktopDirectory || window.__AMDL_DESKTOP__ !== true;
    openRuntimeLogs.title = data.log_directory || "";
    wrapperSetup = data.wrapper_setup || "";
    if (desktopDirectory) {
      document.querySelector("#directory-label").textContent = "此设备上的下载文件夹";
      document.querySelector("#directory-hint").textContent = "选择一个本地文件夹。之后加入队列的任务只会保存到这里。";
      directoryReset.hidden = true;
      directoryPicker.hidden = window.__AMDL_DESKTOP__ !== true;
      userdataCard.hidden = directoryForm.hidden || window.__AMDL_DESKTOP__ !== true || !data.userdata;
      document.querySelector("#userdata-path").textContent = data.userdata?.directory || "";
      userdataMigration.textContent = data.userdata?.pending
        ? "下次启动时迁移到 " + data.userdata.pending
        : data.userdata?.notice || "";
    }
    signedIn = data.regions.length > 0;
    const ready = signedIn && data.storage && data.engine;
    state("top-status", ready ? "可下载" : "等待配置", ready ? "ok" : "warn");
    state("storage", data.storage ? "可写入" : desktopDirectory && !data.directory ? "未选择" : "目录不可用", data.storage ? "ok" : "warn");
    state("engine", data.engine ? "可用" : "不可用", data.engine ? "ok" : "warn");
    const appleText = signedIn ? "已登录 · " + data.regions.join(", ").toUpperCase()
        : data.wrapper ? "未登录" : data.wrapper_connecting ? "正在连接下载器…" : "下载器未连接";
    state("apple", appleText, signedIn ? "ok" : "warn");
    document.querySelector("#login-connection").textContent = wrapperSetup || appleText;
    renderLoginControls();
    displayDirectory(data.directory);
    if (!formatSave && revision === formatRevision) displayFormat(data.download_format);
    defaultDirectory = data.default_directory;
    document.querySelector("#readiness").textContent = ready ? "可运行的任务按加入顺序处理。"
        : "下载目录和 Apple Music 就绪后开始处理。";
  } catch {
    state("top-status", "服务离线", "warn");
    document.querySelector("#readiness").textContent = "无法连接网页服务，稍后会自动重试。";
  }
}

function displayDirectory(path) {
  const changed = directory !== path;
  directory = path;
  document.querySelector("#destination").textContent = path || "未选择文件夹";
  document.querySelector("#job-destination").textContent = path || "未选择文件夹";
  if (changed) syncAlbumButtons();
}

function displayFormat(format) {
  const changed = preferredFormat !== format;
  preferredFormat = format;
  for (const label of document.querySelectorAll("[data-format-label]")) label.textContent = formats[format];
  for (const option of formatOptions.querySelectorAll("input")) option.checked = option.value === format;
  if (changed) syncAlbumButtons();
}

formatOptions.addEventListener("change", event => {
  if (!event.target.matches('input[name="download-format"]') || formatSave) return;
  formatRevision++;
  formatOptions.disabled = true;
  formatMessage.classList.remove("error");
  formatMessage.textContent = "正在保存…";
  formatSave = post("/api/settings/format", {format: event.target.value}).then(result => {
    displayFormat(result.format);
    formatMessage.textContent = "已保存";
  }).catch(error => {
    displayFormat(preferredFormat);
    formatMessage.classList.add("error");
    formatMessage.textContent = error.message;
    throw error;
  }).finally(() => {
    formatOptions.disabled = false;
    formatSave = null;
  });
  formatSave.catch(() => {});
});

function clearDirectoryError() {
  directoryMessage.textContent = "";
  directoryMessage.classList.remove("error");
  directoryInput.removeAttribute("aria-invalid");
}

function openSettings(tab = "directory") {
  directoryInput.value = directory;
  clearDirectoryError();
  chooseSettingsTab(tab);
  if (!settingsDialog.open) settingsDialog.showModal();
}
document.querySelector("#open-settings").addEventListener("click", () => openSettings());
for (const button of document.querySelectorAll("[data-open-format]")) {
  button.addEventListener("click", () => openSettings("format"));
}
document.querySelector("#close-settings").addEventListener("click", () => settingsDialog.close());
settingsDialog.addEventListener("close", () => {
  clearTimeout(studioTimer);
  studioRequest++;
  clearTimeout(updateTimer);
  userdataForm.hidden = true;
  changeUserdata.setAttribute("aria-expanded", "false");
  userdataError.textContent = "";
  loginPassword.value = "";
  loginCode.value = "";
  loginRequested = false;
  logoutConfirm.hidden = true;
  renderLoginControls();
  if (location.hash === "#settings-downloader") history.replaceState(null, "", location.pathname + location.search);
});
directoryInput.addEventListener("input", clearDirectoryError);
directoryReset.addEventListener("click", () => {
  directoryInput.value = defaultDirectory;
  clearDirectoryError();
  directoryInput.focus();
});
directoryPicker.addEventListener("click", async () => {
  directoryPicker.disabled = true;
  clearDirectoryError();
  try {
    await post("/api/desktop/pick-folder", {});
  } catch (error) {
    directoryMessage.classList.add("error");
    directoryMessage.textContent = error.message;
  } finally {
    directoryPicker.disabled = false;
  }
});
window.addEventListener("amdl-desktop-folder", ({detail}) => {
  directoryPicker.disabled = false;
  if (typeof detail === "string" && detail) {
    directoryInput.value = detail;
    directoryForm.requestSubmit();
  } else if (detail?.error) {
    directoryMessage.classList.add("error");
    directoryMessage.textContent = detail.error;
  }
  if (settingsDialog.open) directoryPicker.focus();
});
changeUserdata.addEventListener("click", () => {
  userdataForm.hidden = !userdataForm.hidden;
  changeUserdata.setAttribute("aria-expanded", String(!userdataForm.hidden));
  userdataError.textContent = "";
  if (!userdataForm.hidden) userdataInput.focus();
});
for (const [id, route] of [["open-userdata", "open-userdata"], ["choose-userdata-folder", "pick-userdata"]]) {
  document.querySelector("#" + id).addEventListener("click", async event => {
    const button = event.currentTarget;
    button.disabled = true;
    userdataError.textContent = "";
    try {
      await post("/api/desktop/" + route, {});
    } catch (error) {
      userdataError.textContent = error.message;
    } finally {
      button.disabled = false;
    }
  });
}
window.addEventListener("amdl-desktop-userdata-error", ({detail}) => {
  const errorNode = loginPanel.hidden ? userdataError : runtimeLogsMessage;
  errorNode.textContent = detail || "无法打开文件夹。";
});
openRuntimeLogs.addEventListener("click", async () => {
  runtimeLogsMessage.textContent = "";
  try {
    await post("/api/desktop/open-logs", {});
  } catch (error) {
    runtimeLogsMessage.textContent = error.message;
  }
});
window.addEventListener("amdl-desktop-userdata-folder", ({detail}) => {
  if (detail?.error) userdataError.textContent = detail.error;
  if (typeof detail !== "string" || !detail) return;
  userdataInput.value = detail;
  userdataInput.focus();
});
userdataForm.addEventListener("submit", async event => {
  event.preventDefault();
  const submit = userdataForm.querySelector('button[type="submit"]');
  submit.disabled = true;
  userdataError.textContent = "";
  try {
    const result = await post("/api/desktop/userdata", {directory: userdataInput.value});
    userdataMigration.textContent = "下次启动时迁移到 " + result.pending;
    userdataForm.hidden = true;
    changeUserdata.setAttribute("aria-expanded", "false");
    changeUserdata.focus();
  } catch (error) {
    userdataError.textContent = error.message;
    userdataInput.focus();
  } finally {
    submit.disabled = false;
  }
});
directoryForm.addEventListener("submit", async event => {
  event.preventDefault();
  const submit = directoryForm.querySelector('button[type="submit"]');
  submit.disabled = true;
  clearDirectoryError();
  try {
    const result = await post("/api/settings/directory", {directory: directoryInput.value});
    displayDirectory(result.directory);
    directoryInput.value = result.directory;
    directoryMessage.textContent = "已保存，适用于新任务。";
    await refreshStatus();
  } catch (error) {
    directoryMessage.classList.add("error");
    directoryMessage.textContent = error.message;
    directoryInput.setAttribute("aria-invalid", "true");
    directoryInput.focus();
  } finally {
    submit.disabled = false;
  }
});

for (const tab of settingsTabs) {
  tab.addEventListener("click", () => chooseSettingsTab(tab.dataset.settingsTab));
}
function chooseSettingsTab(tab) {
  const downloaderTab = tab === "downloader";
  for (const item of settingsTabs) item.setAttribute("aria-pressed", String(item.dataset.settingsTab === tab));
  directoryForm.hidden = tab !== "directory";
  userdataCard.hidden = tab !== "directory" || !desktopDirectory || window.__AMDL_DESKTOP__ !== true ||
    !document.querySelector("#userdata-path").textContent;
  formatPanel.hidden = tab !== "format";
  loginPanel.hidden = !downloaderTab;
  updatePanel.hidden = tab !== "update";
  if (!updatePanel.hidden) {
    loadUpdate();
    if (window.__AMDL_DESKTOP__ === true) loadStudio();
  } else {
    clearTimeout(updateTimer);
    clearTimeout(studioTimer);
    studioRequest++;
  }
  if (downloaderTab) renderLoginControls();
}

async function loadStudio(data) {
  clearTimeout(studioTimer);
  const revision = ++studioRequest;
  const api = "/api/studio/update";
  if (data) studioCheck.disabled = studioAuto.disabled = true;
  try {
    const state = data ? await post(api, data) : await request(api);
    if (revision !== studioRequest) return;
    studioRelease.hidden = !state.supported;
    if (!state.supported) return;
    document.querySelector("#studio-version").textContent = "v" + state.current;
    studioAuto.setAttribute("aria-checked", String(state.automatic));
    const busy = ["checking", "downloading", "verifying"].includes(state.phase);
    const downloading = state.phase === "downloading" && state.total > 0;
    studioProgress.hidden = !downloading;
    if (downloading) {
      studioProgress.max = state.total;
      studioProgress.value = state.received;
    }
    studioMessage.textContent = state.message + (downloading ? " " + Math.floor(state.received * 100 / state.total) + "%" : "");
    studioMessage.classList.toggle("error", state.phase === "error");
    const note = document.querySelector("#studio-last-checked");
    const checked = state.checked_at ? new Date(state.checked_at * 1000).toLocaleString("zh-CN", {
      month: "short", day: "numeric", hour: "2-digit", minute: "2-digit",
    }) : "";
    note.textContent = checked ? "上次检查 " + checked : "";
    studioCheck.textContent = busy ? "更新中…" : state.automatic ? "检查更新" : "检查并下载";
    studioCheck.disabled = busy;
    studioAuto.disabled = false;
    if (settingsDialog.open && !updatePanel.hidden)
      studioTimer = setTimeout(loadStudio, busy ? 850 : 15000);
  } catch (error) {
    if (revision !== studioRequest) return;
    studioMessage.textContent = error.message;
    studioMessage.classList.add("error");
    studioCheck.disabled = false;
    studioAuto.disabled = false;
  }
}
studioCheck.addEventListener("click", () => loadStudio({action: "check"}));
studioAuto.addEventListener("click", () => loadStudio({
  action: "automatic", enabled: studioAuto.getAttribute("aria-checked") !== "true",
}));

async function loadUpdate(action) {
  clearTimeout(updateTimer);
  const revision = ++updateRequest;
  if (action) updateCheck.disabled = updateInstall.disabled = true;
  try {
    const url = "/api/settings/update";
    const result = action ? await post(url, {action, version: updateVersion}) : await request(url);
    if (revision !== updateRequest) return;
    document.querySelector("#update-current").textContent = result.current || "无法读取";
    document.querySelector("#update-latest").textContent = result.latest || "尚未检查";
    updateVersion = result.latest;
    updateMessage.textContent = result.message;
    updateMessage.classList.toggle("error", result.phase === "error");
    const working = ["checking", "installing"].includes(result.phase);
    updateCheck.disabled = working;
    updateInstall.disabled = working || !result.available;
    updateInstall.textContent = result.available ? "安装 " + result.latest : "安装更新";
    if (working && settingsDialog.open && !updatePanel.hidden) updateTimer = setTimeout(loadUpdate, 1500);
  } catch (error) {
    if (revision !== updateRequest) return;
    updateMessage.textContent = error.message;
    updateMessage.classList.add("error");
    updateCheck.disabled = false;
    updateInstall.disabled = true;
  }
}
updateCheck.addEventListener("click", () => loadUpdate("check"));
updateInstall.addEventListener("click", () => loadUpdate("install"));

const activeLoginPhases = ["starting", "password", "verifying", "code", "activating"];
function renderLoginControls() {
  const active = activeLoginPhases.includes(loginPhase);
  showLogin.textContent = signedIn ? "切换账号" : "登录";
  showLogin.disabled = active || signingOut || Boolean(wrapperSetup);
  showLogin.setAttribute("aria-expanded", String(loginRequested && !active));
  showLogout.disabled = !signedIn || active || signingOut;
  showLogout.setAttribute("aria-expanded", String(!logoutConfirm.hidden));
  loginForm.hidden = active || !loginRequested;
  loginCodeForm.hidden = loginPhase !== "code";
  loginCancel.hidden = !active || loginPhase === "activating";
}
async function fillLoginAccount() {
  if (!loginRequested || activeLoginPhases.includes(loginPhase)) return;
  loginAccount.focus();
  if (!loginAccount.value) {
    try {
      const {account} = await request("/api/login");
      if (!loginAccount.value) loginAccount.value = account;
    } catch (error) {
      setLoginMessage(error.message, true);
    }
  }
}
showLogin.addEventListener("click", () => {
  loginRequested = !loginRequested;
  logoutConfirm.hidden = true;
  setLoginMessage("");
  renderLoginControls();
  fillLoginAccount();
});
showLogout.addEventListener("click", () => {
  logoutConfirm.hidden = false;
  loginRequested = false;
  loginPassword.value = "";
  setLoginMessage("");
  renderLoginControls();
  document.querySelector("#abort-logout").focus();
});
document.querySelector("#abort-logout").addEventListener("click", () => {
  logoutConfirm.hidden = true;
  renderLoginControls();
  showLogout.focus();
});
confirmLogout.addEventListener("click", async () => {
  signingOut = true;
  confirmLogout.disabled = true;
  logoutConfirm.hidden = true;
  setLoginMessage("正在退出登录…");
  renderLoginControls();
  try {
    await post("/api/logout", {confirm: true});
    signedIn = false;
    document.querySelector("#login-connection").textContent = "未登录";
    setLoginMessage("已退出下载器登录。");
    await Promise.all([refreshStatus(), refreshJobs()]);
  } catch (error) {
    setLoginMessage(error.message, true);
  } finally {
    signingOut = false;
    confirmLogout.disabled = false;
    renderLoginControls();
  }
});
function setLoginMessage(message, error = false) {
  loginMessage.textContent = message;
  loginMessage.classList.toggle("error", error);
}
function rememberLoginToken(token) {
  loginToken = token;
  try {
    if (token) sessionStorage.setItem("amdl-login-attempt", token);
    else sessionStorage.removeItem("amdl-login-attempt");
  } catch {}
}
function updateLogin(result) {
  const previousPhase = loginPhase;
  loginPhase = result.phase;
  if (loginPhase === "done") loginRequested = false;
  setLoginMessage(result.message || (loginPhase === "busy" ? "另一个页面正在登录。" : ""),
    loginPhase === "error");
  renderLoginControls();
  if (loginPhase === "code" && previousPhase !== "code" && settingsDialog.open && !loginPanel.hidden) {
    loginCode.focus();
  }
  clearTimeout(loginTimer);
  if (loginToken && activeLoginPhases.includes(loginPhase)) loginTimer = setTimeout(pollLogin, 1000);
  else {
    rememberLoginToken("");
    loginCancel.disabled = false;
    if (loginPhase === "done") refreshStatus();
  }
}
async function pollLogin() {
  if (!loginToken) return;
  try {
    updateLogin(await post("/api/login", {action: "status", token: loginToken}));
  } catch {
    setLoginMessage("暂时无法读取登录状态，正在重试。", true);
    loginTimer = setTimeout(pollLogin, 1500);
  }
}
loginForm.addEventListener("submit", async event => {
  event.preventDefault();
  const submit = loginForm.querySelector('button[type="submit"]');
  submit.disabled = true;
  try {
    const result = post("/api/login", {action: "start", account: loginAccount.value, password: loginPassword.value});
    loginPassword.value = "";
    const attempt = await result;
    rememberLoginToken(attempt.token);
    updateLogin(attempt);
  } catch (error) {
    setLoginMessage(error.message, true);
  } finally {
    submit.disabled = false;
  }
});
loginCodeForm.addEventListener("submit", async event => {
  event.preventDefault();
  if (!loginToken) return;
  const submit = loginCodeForm.querySelector('button[type="submit"]');
  submit.disabled = true;
  clearTimeout(loginTimer);
  try {
    const result = post("/api/login", {action: "code", token: loginToken, code: loginCode.value});
    loginCode.value = "";
    updateLogin(await result);
  } catch (error) {
    setLoginMessage(error.message, true);
    loginTimer = setTimeout(pollLogin, 1500);
  } finally {
    submit.disabled = false;
  }
});
loginCancel.addEventListener("click", async () => {
  if (!loginToken) return;
  loginCancel.disabled = true;
  try {
    updateLogin(await post("/api/login", {action: "cancel", token: loginToken}));
  } catch (error) {
    setLoginMessage(error.message, true);
    loginCancel.disabled = false;
  }
});
pollLogin();

function element(tag, className, value) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (value) node.textContent = value;
  return node;
}

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS(svg.namespaceURI, "use");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  use.setAttribute("href", "#i-" + name);
  svg.append(use);
  return svg;
}

function jobName(url) {
  const parts = new URL(url).pathname.split("/").filter(Boolean);
  try {
    return parts.length === 4 ? decodeURIComponent(parts[2]).replaceAll("-", " ") : parts.at(-1);
  } catch {
    return parts.at(-1);
  }
}

function setProgress(bar, percent, indeterminate = false) {
  bar.toggleAttribute("data-indeterminate", indeterminate);
  const progress = Math.min(100, Math.max(0, percent || 0));
  if (indeterminate) bar.removeAttribute("aria-valuenow");
  else bar.setAttribute("aria-valuenow", progress);
  bar.style.setProperty("--track-progress", progress + "%");
}

function mediaLabel(media, pending) {
  if (!media) return "";
  return [
    media.extension,
    media.codec || (pending ? "读取文件信息中…" : "编码未识别"),
    media.bit_depth ? media.bit_depth + " bit" : media.codec ? "位深 —" : "",
    media.sample_rate ? (media.sample_rate / 1000) + " kHz" : "",
    media.duration_seconds != null ? clockText(media.duration_seconds) : "",
  ].filter(Boolean).join(" · ");
}

function trackRow() {
  const row = element("li", "track-row");
  const bar = element("span", "track-bar");
  bar.setAttribute("role", "progressbar");
  bar.setAttribute("aria-valuemin", "0");
  bar.setAttribute("aria-valuemax", "100");
  bar.append(element("span", "track-fill"));
  row.append(element("span", "track-number"), element("span", "track-copy"), bar, element("span", "track-status"));
  return row;
}

function paintTrack(row, track, pending) {
  const name = track.name || "曲目 " + track.number;
  const [number, copy, bar, mark] = row.children;
  const signature = JSON.stringify([name, track.artist, track.playback, track.playback_error]);
  if (row.dataset.content !== signature) {
    row.dataset.content = signature;
    number.textContent = track.number;
    const title = element("span", "track-title", name);
    title.title = name;
    copy.replaceChildren(title);
    if (track.artist) copy.append(element("small", "track-artist", track.artist));
    copy.append(element("small", "track-media"));
    if (track.playback_error) {
      const warning = element("small", "track-warning");
      warning.append(icon("warning"), document.createTextNode(track.playback_error + "，不可播放"));
      copy.append(warning);
    }
    if (track.playback || track.playback_error) {
      const play = element("button", "track-play icon-button");
      play.type = "button";
      play.disabled = !track.playback;
      play.title = track.playback ? "播放" : track.playback_error;
      play.setAttribute("aria-label", track.playback ? "播放 " + name : name + "不可播放");
      play.append(icon("play"));
      play.addEventListener("click", () => selectPlayback(track.playback));
      number.append(play);
    }
    bar.setAttribute("aria-label", name + " 下载进度");
  }
  const properties = copy.querySelector(".track-media");
  const fileInfo = mediaLabel(track.media, pending);
  if (properties.textContent !== fileInfo) properties.textContent = fileInfo;
  properties.hidden = !fileInfo;
  setProgress(bar, track.percent, track.state === "running" && track.percent == null);
  let label = {queued: "等待中", completed: "已完成", failed: "失败", unavailable: "不可用",
    interrupted: "已中断", not_started: "未开始", cancelled: "已取消"}[track.state] || "状态未记录";
  if (track.state === "running") label = track.percent == null ? "正在处理" : track.percent === 100 ? "正在收尾" : track.percent + "%";
  if (mark.dataset.label !== label || row.dataset.state !== track.state) {
    mark.replaceChildren();
    if (track.state === "completed") {
      const tick = element("span", "track-tick", "✓");
      tick.setAttribute("aria-hidden", "true");
      mark.append(tick);
    }
    mark.append(label);
    mark.dataset.label = label;
  }
  row.dataset.state = track.state;
}

function paintTracks(list, data) {
  data.tracks.forEach((track, index) => {
    const slot = (track.id || "") + ":" + track.number;
    let row = list.children[index];
    if (!row || row.dataset.slot !== slot) {
      const fresh = trackRow();
      fresh.dataset.slot = slot;
      if (row) row.replaceWith(fresh);
      else list.append(fresh);
      row = fresh;
    }
    paintTrack(row, track, data.media_pending);
  });
  while (list.children.length > data.tracks.length) list.lastElementChild.remove();
}

async function refreshJobDetails(card, force = false) {
  const active = card.dataset.jobState === "running" || card.dataset.mediaPending === "1";
  if (card.dataset.loading || (!force && !active && Date.now() - Number(card.dataset.detailsLoaded || 0) < 7500)) return;
  card.dataset.loading = "1";
  const log = card.querySelector(".job-log");
  const tracks = card.querySelector(".track-list");
  const empty = card.querySelector(".track-empty");
  try {
    const data = await request("/api/jobs/" + card.dataset.id);
    const current = JSON.stringify([data.media_pending, data.tracks]);
    if (tracks.dataset.snapshot !== current) {
      paintTracks(tracks, data);
      tracks.dataset.snapshot = current;
    }
    card.dataset.mediaPending = data.media_pending ? "1" : "";
    const blocked = data.tracks.filter(track => track.playback_error).length;
    const warning = card.querySelector(".job-playback-warning");
    warning.hidden = blocked === 0;
    warning.textContent = blocked ? blocked + " 首已完成曲目无法播放，请检查此任务的保存目录。" : "";
    empty.hidden = data.tracks.length > 0;
    if (card.dataset.jobState === "running") {
      const currentTrack = data.tracks.find(track => track.state === "running");
      updateDock(currentTrack);
    }
    card.querySelector(".tracks-title").textContent = data.tracks.length
      ? "曲目 · " + data.tracks.filter(track => track.state === "completed").length + " / " + data.tracks.length
      : "曲目进度";
    empty.textContent = card.dataset.jobState === "running" ? "正在读取曲目…" : "暂无曲目进度记录。";
    const content = data.log || "这项任务还没有运行日志。";
    if (log.textContent !== content) log.textContent = content;
    card.dataset.detailsLoaded = Date.now();
  } catch {
    empty.hidden = false;
    empty.textContent = "暂时无法读取曲目进度。";
  } finally {
    delete card.dataset.loading;
  }
}

function jobCard(job, rawOpen, previousTracks) {
  const card = element("details", "job");
  card.dataset.id = job.id;
  card.dataset.jobState = job.state;
  const summary = element("summary");
  const format = element("span", "job-format", formats[job.format]);
  const label = element("span", "job-title", job.alias || job.title || jobName(job.url));
  label.title = job.url;
  const stateLabel = element("span", "job-state", states[job.state][0]);
  stateLabel.dataset.state = states[job.state][1];
  summary.append(format, label, stateLabel);

  const meta = element("div", "job-meta");
  const date = new Date(job.created * 1000).toLocaleString("zh-Hans", { dateStyle: "short", timeStyle: "short" });
  meta.append(element("p", "", job.message ? date + " · " + job.message : date));
  meta.append(sourceLink(job.url, "打开来源"));
  if (job.directory) {
    meta.append(element("p", "job-directory", "保存至 " + job.directory));
    if (window.__AMDL_DESKTOP__ === true) {
      meta.append(rowButton("打开任务目录", () => desktopOpen("open-downloads", {job: job.id})));
    }
  }
  if (job.state === "queued") {
    const cancel = element("button", "cancel", "取消任务");
    cancel.type = "button";
    cancel.addEventListener("click", async () => {
      cancel.disabled = true;
      try {
        await request("/api/jobs/" + job.id + "/cancel", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: "{}",
        });
        await refreshJobs();
      } catch (error) {
        document.querySelector("#queue-message").textContent = error.message;
        cancel.disabled = false;
      }
    });
    meta.append(cancel);
  }
  if (job.state !== "running") {
    const remove = rowButton("删除记录", () => openRecordsDialog("jobs", "delete", job.id, label.textContent));
    remove.classList.add("danger");
    meta.append(remove);
  }
  const album = new URL(job.url);
  if (["completed", "failed", "cancelled"].includes(job.state) &&
      album.pathname.split("/")[2] === "album" && !album.searchParams.has("i")) {
    meta.append(rowButton("再次下载", () => repeatAlbum(job.id)));
  }
  const raw = element("details", "job-raw");
  raw.open = rawOpen.has(job.id);
  raw.append(element("summary", "", "原始日志"), element("pre", "job-log", "正在读取日志…"));
  const progress = element("section", "job-tracks");
  const warning = element("p", "job-playback-warning");
  warning.hidden = true;
  progress.append(element("h3", "tracks-title", "曲目进度"), warning,
    element("p", "hint track-empty", "正在读取曲目…"), previousTracks || element("ul", "track-list"), raw);
  card.append(summary, meta, progress);
  card.addEventListener("toggle", () => {
    if (!card.isConnected) return;
    if (card.open) {
      expandedJobs.add(job.id);
      refreshJobDetails(card, true);
    } else {
      expandedJobs.delete(job.id);
    }
  });
  card.open = expandedJobs.has(job.id);
  return card;
}

function renderJobs() {
  const visible = jobs.filter(job => filter === "all" || (
    filter === "active" ? ["queued", "running"].includes(job.state) : job.state === filter
  ));
  const focusedId = document.activeElement.closest(".job")?.dataset.id;
  const rawOpen = new Set([...list.querySelectorAll(".job-raw[open]")].map(raw => Number(raw.closest(".job").dataset.id)));
  const oldTracks = new Map([...list.querySelectorAll(".job[open]")].map(card => [Number(card.dataset.id), card.querySelector(".track-list")]));
  list.replaceChildren(...visible.map(job => jobCard(job, rawOpen, oldTracks.get(job.id))));
  if (focusedId) list.querySelector('[data-id="' + focusedId + '"] summary')?.focus({preventScroll: true});
  document.querySelector("#job-count").textContent = jobs.length;
  updateDock();
  document.querySelector("#empty").hidden = visible.length > 0;
  document.querySelector("#empty-title").textContent = jobs.length ? "没有符合筛选条件的任务" : "还没有任务";
  document.querySelector("#empty-hint").hidden = jobs.length > 0;
}

function updateDock(track) {
  if (playingIndex >= 0) {
    renderPlayer();
    return;
  }
  const pending = jobs.filter(job => job.state === "queued").length;
  const running = jobs.find(job => job.state === "running");
  const done = jobs.filter(job => job.state === "completed").length;
  document.querySelector("#dock-title").textContent = running
    ? (track?.name || running.alias || running.title || jobName(running.url)) : "下载队列";
  document.querySelector("#dock-status").textContent = running
    ? [track?.percent != null ? "下载中 · " + track.percent + "%" : "下载中", pending ? pending + " 项等待" : ""].filter(Boolean).join(" · ")
    : pending ? pending + " 项等待" : done ? done + " 项已完成" : "暂无任务";
  const meter = document.querySelector("#dock-progress");
  meter.hidden = !running || track?.percent == null;
  if (!meter.hidden) setProgress(meter, track.percent);
}

function clockText(value) {
  const seconds = Math.max(0, Math.floor(value || 0));
  return Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
}

function controlIcon(button, glyph, label) {
  if (button.dataset.glyph !== glyph) {
    button.replaceChildren(icon(glyph));
    button.dataset.glyph = glyph;
  }
  button.setAttribute("aria-label", label);
  button.title = label;
}

function renderPlayer() {
  const song = playback[playingIndex];
  controlIcon(playerPlay, audio.paused ? "play" : "pause", audio.paused ? "播放" : "暂停");
  playerPrev.disabled = !song || playingIndex === 0 && audio.currentTime < 3;
  playerNext.disabled = !song || playingIndex >= playback.length - 1;
  if (!song) return;
  document.querySelector("#dock-title").textContent = song.name;
  const indexLabel = (playingIndex + 1) + " / " + playback.length;
  document.querySelector("#dock-status").textContent = playbackMessage || [song.artist, indexLabel].filter(Boolean).join(" · ");
  document.querySelector("#dock-progress").hidden = true;
  const mark = document.querySelector(".dock-mark");
  if (mark.dataset.cover !== song.artwork) {
    addArtwork(mark, song.artwork, 80);
    if (!mark.firstChild) mark.append(icon("music"));
    mark.dataset.cover = song.artwork;
  }
  const duration = Number.isFinite(audio.duration) ? audio.duration : 0;
  document.querySelector("#seek-control").hidden = !duration;
  if (duration) {
    playerSeek.max = duration;
    playerSeek.value = audio.currentTime;
    playerSeek.style.setProperty("--seek-pos", Math.min(100,100 * audio.currentTime / duration) + "%");
    document.querySelector("#elapsed-time").textContent = clockText(audio.currentTime);
    document.querySelector("#total-time").textContent = clockText(duration);
    playerSeek.setAttribute("aria-valuetext", clockText(audio.currentTime) + " / " + clockText(duration));
  }
}

function startPlayback(index) {
  if (index < 0 || index >= playback.length) return;
  playingIndex = index;
  playbackMessage = "";
  audio.src = playback[index].src;
  renderPlayer();
  resumePlayback();
}

function resumePlayback() {
  audio.play().catch(error => {
    if (error.name === "NotAllowedError") {
      playbackMessage = "请点击播放继续";
      renderPlayer();
    }
  });
}

async function selectPlayback(key) {
  try {
    const data = await request("/api/playback");
    const canonical = data.aliases[key] || key;
    const index = key ? data.items.findIndex(song => song.key === canonical) : 0;
    if (!data.items.length || index < 0) {
      if (playingIndex >= 0) playbackMessage = "所选文件已无法访问";
      else document.querySelector("#dock-status").textContent = data.unavailable
        ? "下载目录中的音频文件无法读取" : "没有找到可播放的下载文件";
      if (playingIndex >= 0) renderPlayer();
      refreshJobMedia(key);
      return;
    }
    playback = data.items;
    startPlayback(index);
  } catch {
    document.querySelector("#dock-status").textContent = "无法读取本地播放队列";
  }
}

function refreshJobMedia(key) {
  if (!key) return;
  const job = list.querySelector('[data-id="' + key.split(":")[0] + '"]');
  if (job?.open) refreshJobDetails(job, true);
}

async function resumeChecked() {
  const song = playback[playingIndex];
  if (!song) return;
  try {
    const available = await request("/api/playback");
    if (playback[playingIndex] !== song) return;
    if (!available.items.some(item => item.key === song.key)) {
      playbackMessage = "原下载文件无法读取，已禁止播放";
      renderPlayer();
      refreshJobMedia(song.key);
      return;
    }
    resumePlayback();
  } catch {
    playbackMessage = "暂时无法确认下载文件";
    renderPlayer();
  }
}

playerPlay.addEventListener("click", () => {
  if (playingIndex < 0 || audio.error) selectPlayback();
  else if (audio.ended) selectPlayback();
  else if (audio.paused) resumeChecked();
  else audio.pause();
});
playerPrev.addEventListener("click", () => {
  if (audio.currentTime > 3 || playingIndex === 0) audio.currentTime = 0;
  else startPlayback(playingIndex - 1);
});
playerNext.addEventListener("click", () => startPlayback(playingIndex + 1));
const volumeStorage = "amdl-player-volume";
let audibleVolume = 1;
try {
  const saved = JSON.parse(localStorage.getItem(volumeStorage));
  if (typeof saved?.volume === "number" && saved.volume >= 0 && saved.volume <= 1) audio.volume = saved.volume;
  audio.muted = saved?.muted === true;
  audibleVolume = audio.volume || 1;
} catch {}
function syncVolume() {
  const percent = Math.round(audio.volume * 100);
  volumeRange.value = percent;
  volumeRange.style.setProperty("--seek-pos", percent + "%");
  volumeRange.setAttribute("aria-valuetext", percent + "%");
  volumeValue.value = percent + "%";
  const muted = audio.muted || percent === 0;
  volumeMute.textContent = muted ? "取消静音" : "静音";
  volumeMute.setAttribute("aria-pressed", String(muted));
  controlIcon(playerVolume, muted ? "muted" : "volume", "调节音量");
}
function setVolumePanel(shown, restoreFocus = false) {
  volumePanel.hidden = !shown;
  playerVolume.setAttribute("aria-expanded", String(shown));
  if (shown) volumeRange.focus({preventScroll: true});
  else if (restoreFocus) playerVolume.focus({preventScroll: true});
}
playerVolume.addEventListener("click", () => setVolumePanel(volumePanel.hidden));
document.addEventListener("pointerdown", event => {
  if (!volumePanel.hidden && !event.target.closest(".volume-control")) setVolumePanel(false);
});
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && !volumePanel.hidden) setVolumePanel(false, true);
});
volumeRange.addEventListener("input", () => {
  audio.volume = Number(volumeRange.value) / 100;
  audio.muted = false;
  syncVolume();
});
volumeMute.addEventListener("click", () => {
  if (audio.volume === 0) {
    audio.volume = audibleVolume;
    audio.muted = false;
  } else {
    audio.muted = !audio.muted;
  }
  syncVolume();
});
audio.addEventListener("volumechange", () => {
  if (audio.volume > 0) audibleVolume = audio.volume;
  try { localStorage.setItem(volumeStorage, JSON.stringify({volume: audio.volume, muted: audio.muted})); } catch {}
  syncVolume();
});
syncVolume();
playerSeek.addEventListener("input", () => {
  if (Number.isFinite(audio.duration)) audio.currentTime = Number(playerSeek.value);
});
for (const event of ["play", "pause", "timeupdate", "durationchange"]) audio.addEventListener(event, renderPlayer);
audio.addEventListener("playing", () => { playbackMessage = ""; renderPlayer(); });
audio.addEventListener("ended", () => {
  if (playingIndex < playback.length - 1) startPlayback(playingIndex + 1);
  else {
    playbackMessage = "播放完毕";
    renderPlayer();
  }
});
audio.addEventListener("error", () => {
  if (playingIndex >= 0 && playingIndex < playback.length - 1) startPlayback(playingIndex + 1);
  else if (playingIndex >= 0) {
    playbackMessage = "文件无法读取";
    renderPlayer();
  }
});

async function refreshJobs() {
  try {
    const data = await request("/api/jobs");
    const signature = JSON.stringify(data);
    if (signature !== previous) {
      previous = signature;
      jobs = data;
      for (const job of jobs) {
        if (!knownJobs.has(job.id) && ["queued", "running"].includes(job.state)) expandedJobs.add(job.id);
        knownJobs.add(job.id);
      }
      renderJobs();
      syncAlbumButtons();
    }
    document.querySelector("#queue-message").textContent = "";
    for (const card of list.querySelectorAll(".job[open]")) refreshJobDetails(card);
  } catch {
    document.querySelector("#queue-message").textContent = "暂时无法加载任务。";
  }
}

const jobFilters = document.querySelectorAll("[data-filter]");
function setJobFilter(value) {
  filter = value;
  for (const button of jobFilters) button.setAttribute("aria-pressed", String(button.dataset.filter === value));
  renderJobs();
}
jobFilters.forEach(button => button.addEventListener("click", () => setJobFilter(button.dataset.filter)));

async function showAddedJobs(result) {
  for (const id of result.ids || []) expandedJobs.add(id);
  if (filter === "completed") setJobFilter("all");
  if ((result.ids || []).some(id => knownJobs.has(id))) renderJobs();
  await Promise.all([refreshJobs(), refreshHistory()]);
}

function confirmLocalFiles(confirmation) {
  if (overwriteDialog.open) throw new Error("请先处理已打开的覆盖确认。");
  document.querySelector("#overwrite-note").textContent =
    (confirmation.changed ? "确认期间文件有变化，请重新选择。保存目录 " : "保存目录 ") + confirmation.directory;
  document.querySelector("#overwrite-items").replaceChildren(...confirmation.albums.map(album => {
    const item = element("li");
    item.append(element("strong", "", album.title),
      element("small", "hint", (formats[album.format] || album.format) + " · 本地已有 " + album.files + " 个文件"));
    return item;
  }));
  overwriteDialog.returnValue = "cancel";
  return new Promise(resolve => {
    overwriteDialog.addEventListener("close", () => resolve(overwriteDialog.returnValue), {once: true});
    overwriteDialog.showModal();
  });
}

async function submitDownload(payload) {
  let result = await post("/api/jobs", payload);
  while (result.confirmation) {
    const {token} = result.confirmation;
    const overwrite = await confirmLocalFiles(result.confirmation);
    if (overwrite !== "keep" && overwrite !== "replace") return null;
    result = await post("/api/jobs", {token, overwrite});
  }
  return result;
}

function downloadFeedback(result) {
  return [
    result.added ? "已加入 " + result.added + " 个任务。" : "",
    result.kept ? result.kept + " 张专辑的文件已齐全，未重复加入。" : "",
    result.duplicates ? result.duplicates + " 项已在队列中，未重复加入。" : "",
  ].filter(Boolean).join(" ") || "没有新任务。";
}

async function repeatAlbum(id) {
  const notice = document.querySelector("#queue-message");
  notice.textContent = "正在检查本地文件…";
  try {
    const result = await submitDownload({repeat_job: id});
    if (result?.added) await showAddedJobs(result);
    notice.textContent = result ? downloadFeedback(result) : "已取消。";
  } catch (error) {
    notice.textContent = error.message;
  }
}

function feedback(text, failed) {
  formMessage.textContent = text;
  formMessage.classList.toggle("error", failed);
  if (failed) links.setAttribute("aria-invalid", "true");
  else links.removeAttribute("aria-invalid");
}

links.addEventListener("input", () => feedback("", false));
form.addEventListener("submit", async event => {
  event.preventDefault();
  const submit = form.querySelector("button[type=submit]");
  submit.disabled = true;
  feedback("正在读取完整曲目…", false);
  try {
    if (formatSave) await formatSave;
    const result = await submitDownload({links: links.value});
    if (!result) {
      feedback("已取消，链接保留在输入框中。", false);
      return;
    }
    links.value = "";
    feedback(downloadFeedback(result), false);
    if (result.added) await showAddedJobs(result);
  } catch (error) {
    feedback(error.message, true);
    links.focus();
  } finally {
    submit.disabled = false;
  }
});

function useLink(url) {
  window.location.hash = "#download";
  syncNavigation();
  const existing = links.value.trim().split(/\s+/).filter(Boolean);
  if (!existing.includes(url)) existing.push(url);
  links.value = existing.join("\n");
  feedback("链接已填入。", false);
  links.focus();
}

function rowButton(label, action) {
  const button = element("button", "secondary", label);
  button.type = "button";
  button.addEventListener("click", action);
  return button;
}

function sourceLink(url, label) {
  const link = element("a", "", label);
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.dataset.appleSource = "";
  return link;
}

function albumKey(url, format) {
  const source = new URL(url);
  const [, region, kind] = source.pathname.split("/");
  const id = source.searchParams.get("i");
  return [format, region, id ? "song" : kind, id || source.pathname.split("/").filter(Boolean).at(-1)].join(":");
}

function activeAlbumKeys() {
  return new Set(jobs.filter(job => (job.state === "queued" || job.state === "running") && job.directory === directory)
    .map(job => albumKey(job.url, job.format)));
}

function syncAlbumButtons() {
  const queuedAlbums = activeAlbumKeys();
  for (const button of document.querySelectorAll("[data-album-url]")) {
    const key = albumKey(button.dataset.albumUrl, preferredFormat);
    const queued = queuedAlbums.has(key);
    const pending = pendingAlbums.has(key);
    const action = queued ? "已加入队列" : pending ? "正在读取曲目" : "加入队列";
    if (button.dataset.queueStatus === action) continue;
    button.dataset.queueStatus = action;
    button.disabled = pending || queued;
    button.title = action;
    button.setAttribute("aria-label", action + "：" + button.dataset.albumName);
    button.toggleAttribute("aria-busy", pending);
    button.replaceChildren(icon(queued ? "check" : pending ? "history" : "add"));
    if (button.id === "detail-enqueue") button.append(element("span", "", action));
  }
}

async function queueAlbum(url) {
  const notice = window.location.hash.startsWith("#album/") ? detailMessage : catalogMessage;
  if (formatSave) {
    try { await formatSave; }
    catch (error) {
      notice.classList.add("error");
      notice.textContent = error.message;
      return;
    }
  }
  const key = albumKey(url, preferredFormat);
  if (activeAlbumKeys().has(key) || pendingAlbums.has(key)) return;
  pendingAlbums.add(key);
  syncAlbumButtons();
  try {
    const result = await submitDownload({links: url});
    notice.classList.remove("error");
    notice.textContent = result ? downloadFeedback(result) : "已取消。";
    if (result?.added) await showAddedJobs(result);
  } catch (error) {
    notice.classList.add("error");
    notice.textContent = error.message;
  } finally {
    pendingAlbums.delete(key);
    syncAlbumButtons();
  }
}

function addArtwork(frame, template, size = 120) {
  frame.replaceChildren();
  const coverURL = (template || "").replaceAll("{w}", size).replaceAll("{h}", size);
  if (/^https:\/\/[a-z0-9.-]+\.mzstatic\.com\//i.test(coverURL)) {
    const cover = element("img");
    cover.src = coverURL;
    cover.alt = "";
    cover.loading = "lazy";
    cover.addEventListener("error", () => cover.remove(), {once: true});
    frame.append(cover);
  }
}

function setArtistPalette(artist, releases) {
  const cover = artist.artwork || releases[0]?.artwork;
  const art = document.querySelector("#artist-ambient");
  if (art.dataset.source !== (cover || "")) {
    addArtwork(art, cover, 360);
    art.dataset.source = cover || "";
  }
  const valid = value => typeof value === "string" && /^[\da-f]{6}$/i.test(value);
  const colors = [artist.background, releases[0]?.background, releases[1]?.background].filter(valid);
  const light = [artist.foreground, releases[0]?.foreground, releases[1]?.foreground].find(valid);
  function mist(hex, base, saturation) {
    if (!hex) return "";
    const rgb = hex.match(/../g).map(byte => parseInt(byte, 16));
    const luma = rgb[0] * .2126 + rgb[1] * .7152 + rgb[2] * .0722;
    const exposure = base + luma * .16;
    const toned = rgb.map(channel => Math.round(Math.min(114, Math.max(27, exposure + (channel - luma) * saturation))));
    return "rgb(" + toned.join(",") + ")";
  }
  for (const [prop, value] of [
    ["--art-dark", mist(colors[0], 39, .40)],
    ["--art-middle", mist(colors[1] || colors[0], 35, .34)],
    ["--art-light", mist(light || colors.at(-1), 60, .28)],
  ]) {
    if (value) document.body.style.setProperty(prop, value);
    else document.body.style.removeProperty(prop);
  }
}

function artistRow(record) {
  const row = element("article", "link-row");
  const copy = element("div", "link-copy");
  copy.append(element("strong", "", record.name), sourceLink(record.url, "在 Apple Music 打开"));
  row.append(copy, rowButton("查看专辑", () => openArtist(record.url)));
  return row;
}

function albumCard(record) {
  const card = element("article", "album-card");
  const albumHash = "#album/" + encodeURIComponent(record.url);
  const artwork = element("a", "artwork");
  artwork.href = albumHash;
  artwork.tabIndex = -1;
  artwork.setAttribute("aria-hidden", "true");
  addArtwork(artwork, record.artwork, albumView === "grid" ? 360 : 120);
  const copy = element("div", "album-copy");
  const title = element("a", "album-name", record.name);
  title.href = albumHash;
  title.title = record.name;
  const date = element("time", "", localizedReleaseDate(record.date));
  if (record.date) date.dateTime = record.date;
  copy.append(title, date);
  const enqueue = rowButton("", () => queueAlbum(record.url));
  enqueue.classList.add("album-enqueue");
  enqueue.dataset.albumUrl = record.url;
  enqueue.dataset.albumName = record.name;
  card.append(artwork, copy, enqueue);
  return card;
}

function localizedReleaseDate(date) {
  if (!date) return "";
  const [year, month, day] = date.split("-");
  return year + "年" + (month ? Number(month) + "月" : "") + (day ? Number(day) + "日" : "");
}

function albumTrack(track, album, url) {
  const row = element("li", "detail-song");
  const copy = element("div", "detail-song-copy");
  copy.append(element("span", "detail-song-name", track.name));
  if (track.artist) copy.append(element("small", "hint", track.artist));
  const seconds = track.duration ? Math.floor(track.duration / 1000) : 0;
  const time = seconds ? Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0") : "";
  const button = rowButton("", () => queueAlbum(button.dataset.albumUrl));
  button.classList.add("album-enqueue");
  button.dataset.albumUrl = url + "?i=" + encodeURIComponent(track.id);
  button.dataset.albumName = track.name || album.name;
  row.append(element("span", "detail-song-number", String(track.track_number || track.number)), copy,
    element("span", "detail-duration", time), button);
  return row;
}

function paintAlbumDetail(result, url) {
  const album = result.album;
  setArtistPalette(album, []);
  detailContent.hidden = false;
  detailSource.hidden = false;
  detailSource.href = url;
  document.querySelector("#detail-title").textContent = album.name;
  document.querySelector("#detail-artist").textContent = album.artist;
  document.querySelector("#detail-meta").textContent = [album.genre, localizedReleaseDate(album.date)].filter(Boolean).join(" · ");
  addArtwork(document.querySelector("#detail-artwork"), album.artwork, 640);
  const enqueue = document.querySelector("#detail-enqueue");
  enqueue.dataset.albumUrl = url;
  enqueue.dataset.albumName = album.name;
  delete enqueue.dataset.queueStatus;
  const discs = new Map();
  for (const track of result.tracks) {
    const disc = track.disc || 1;
    if (!discs.has(disc)) discs.set(disc, []);
    discs.get(disc).push(track);
  }
  document.querySelector("#detail-tracks").replaceChildren(...Array.from(discs, ([disc, tracks]) => {
    const group = element("section", "detail-disc");
    const list = element("ol", "detail-song-list");
    list.append(...tracks.map(track => albumTrack(track, album, url)));
    if (discs.size > 1) group.append(element("h2", "", "第 " + disc + " 张光盘"));
    group.append(list);
    return group;
  }));
  document.querySelector("#detail-footer").textContent = result.tracks.length + " 首歌曲";
  detailMessage.textContent = "";
  syncAlbumButtons();
}

async function loadAlbumDetail(hash) {
  let url = "";
  try { url = decodeURIComponent(hash.slice("#album/".length)); } catch {}
  if (selectedAlbum.url === url && selectedAlbum.data) {
    paintAlbumDetail(selectedAlbum.data, url);
    return;
  }
  const request = {url, data: null};
  selectedAlbum = request;
  detailSource.hidden = detailContent.hidden = true;
  detailMessage.classList.remove("error");
  detailMessage.textContent = "正在读取专辑…";
  const preview = artistAlbums.find(album => album.url === url);
  setArtistPalette(preview || {}, []);
  try {
    const result = await post("/api/catalog", {query: url, mode: "album"});
    if (selectedAlbum !== request || window.location.hash !== hash) return;
    request.data = result;
    paintAlbumDetail(result, url);
  } catch (error) {
    if (selectedAlbum !== request || window.location.hash !== hash) return;
    detailMessage.classList.add("error");
    detailMessage.textContent = error.message;
  }
}

document.querySelector("#detail-enqueue").addEventListener("click", event => queueAlbum(event.currentTarget.dataset.albumUrl));

function renderAlbumPage() {
  const size = Number(albumPageSize.value);
  const totalPages = Math.max(1, Math.ceil(orderedAlbums.length / size));
  albumPage = Math.min(totalPages, Math.max(1, albumPage));
  const first = (albumPage - 1) * size;
  const page = orderedAlbums.slice(first, first + size);
  catalogResults.className = albumView === "grid" ? "album-grid" : "album-list";
  catalogResults.replaceChildren(...page.map(albumCard));
  syncAlbumButtons();
  albumPager.hidden = !page.length;
  albumPageInput.value = albumPage;
  albumPageInput.max = totalPages;
  albumPrev.disabled = albumPage === 1;
  albumNext.disabled = albumPage === totalPages;
  document.querySelector("#album-pages").textContent = "/ " + totalPages;
  document.querySelector("#album-range").textContent = page.length
    ? "第 " + (first + 1) + "–" + (first + page.length) + " 张，共 " + orderedAlbums.length + " 张"
    : "";
}

function renderAlbums() {
  orderedAlbums = [...artistAlbums];
  if (albumOrder.value === "oldest") {
    orderedAlbums.sort((a, b) => {
      if (!a.date || !b.date) return Number(!a.date) - Number(!b.date);
      return a.date.localeCompare(b.date);
    });
  }
  albumPage = 1;
  renderAlbumPage();
}

function goToAlbumPage(page) {
  if (page === albumPage) return;
  albumPage = page;
  renderAlbumPage();
  catalogResults.scrollIntoView({block: "start"});
}

async function lookupArtist(query) {
  if (catalogBusy) return;
  catalogBusy = true;
  const submit = artistForm.querySelector('button[type="submit"]');
  submit.disabled = true;
  artistMessage.classList.remove("error");
  artistQuery.removeAttribute("aria-invalid");
  artistMessage.textContent = "正在读取 Apple Music 目录…";
  artistResults.replaceChildren();
  try {
    const data = await post("/api/catalog", {
      query,
      storefront: document.querySelector("#artist-storefront").value,
      allAlbums: true,
    });
    if (data.artists) {
      artistMessage.textContent = data.artists.length ? "选择歌手查看专辑。" : "没有找到匹配的歌手。";
      artistResults.replaceChildren(...data.artists.map(artistRow));
    } else {
      artistAlbums = data.albums;
      document.querySelector("#current-artist").textContent = data.artist.name;
      document.querySelector("#album-total").textContent = artistAlbums.length + " 张专辑";
      if (artistQuery.value === query && data.artist.url) {
        try { artistQuery.value = decodeURI(data.artist.url); } catch {}
      }
      document.querySelector("#artist-source").href = data.artist.url || query;
      addArtwork(document.querySelector("#artist-artwork"), data.artist.artwork, 400);
      activeArtist = data.artist;
      latestRelease.hidden = !artistAlbums.length;
      latestItem.replaceChildren(...artistAlbums.slice(0, 1).map(albumCard));
      recentReleases.hidden = artistAlbums.length < 2;
      recentReleaseList.replaceChildren(...artistAlbums.slice(1, 4).map(albumCard));
      albumControls.hidden = !artistAlbums.length;
      document.querySelector("#show-albums").disabled = !artistAlbums.length;
      artistMessage.textContent = "";
      catalogMessage.classList.remove("error");
      catalogMessage.textContent = artistAlbums.length ? "" : "这个地区没有可查看的专辑。";
      renderAlbums();
      hasArtist = true;
      window.location.hash = "#artist";
      syncNavigation();
      window.scrollTo(0, 0);
      refreshHistory();
    }
  } catch (error) {
    artistMessage.classList.add("error");
    artistMessage.textContent = error.message;
  } finally {
    catalogBusy = false;
    submit.disabled = false;
  }
}

function openArtist(url) {
  artistQuery.value = url;
  window.location.hash = "#search";
  syncNavigation();
  lookupArtist(url);
}

artistForm.addEventListener("submit", event => {
  event.preventDefault();
  try {
    const url = new URL(artistQuery.value.trim());
    if (url.origin === "https://music.apple.com" && /^\/[a-z]{2}\/album\//i.test(url.pathname)) {
      window.location.hash = "#album/" + encodeURIComponent(url.origin + url.pathname);
      return;
    }
  } catch {}
  lookupArtist(artistQuery.value);
});
albumOrder.addEventListener("change", renderAlbums);
document.querySelector("#show-albums").addEventListener("click", () => {
  albumControls.focus({preventScroll: true});
  albumControls.scrollIntoView({block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth"});
});
albumPageSize.addEventListener("change", () => {
  albumPage = 1;
  renderAlbumPage();
});
albumPrev.addEventListener("click", () => goToAlbumPage(albumPage - 1));
albumNext.addEventListener("click", () => goToAlbumPage(albumPage + 1));
document.querySelector("#album-jump-form").addEventListener("submit", event => {
  event.preventDefault();
  goToAlbumPage(Number(albumPageInput.value));
});
try {
  if (localStorage.getItem("amdl-album-view") === "list") albumView = "list";
} catch {}
function syncViewButtons() {
  for (const button of viewButtons) button.setAttribute("aria-pressed", String(button.dataset.albumView === albumView));
}
syncViewButtons();
viewButtons.forEach(button => button.addEventListener("click", () => {
  albumView = button.dataset.albumView;
  try { localStorage.setItem("amdl-album-view", albumView); } catch {}
  syncViewButtons();
  renderAlbumPage();
}));

function renderHistory() {
  const term = historyFilter.value.trim().toLowerCase();
  const matching = historyEntries.filter(record =>
    [record.url, record.title, record.alias, jobName(record.url)].some(value => value.toLowerCase().includes(term))
  );
  document.querySelector("#history-count").textContent = historyEntries.length;
  const recent = historyEntries.filter(record => new URL(record.url).pathname.split("/")[2] === "artist").slice(0, 6);
  document.querySelector("#recent-artists").hidden = !recent.length;
  document.querySelector("#recent-list").replaceChildren(...recent.map(record =>
    artistRow({...record, name: record.alias || record.title || jobName(record.url)})));
  historyMessage.textContent = matching.length ? "" : (term ? "没有符合条件的链接。" : "提交下载或查看歌手后，链接会自动保存在这里。");
  historyResults.replaceChildren(...matching.map(record => {
    const row = element("article", "link-row");
    const label = record.alias || record.title || jobName(record.url);
    const copy = element("div", "link-copy");
    copy.append(element("strong", "", label), sourceLink(record.url, record.url));
    const actions = element("div", "link-actions");
    const edit = rowButton("编辑别名", () => editAlias(record));
    edit.dataset.historyId = record.id;
    const isArtist = new URL(record.url).pathname.split("/")[2] === "artist";
    const use = isArtist ? rowButton("查看专辑", () => openArtist(record.url))
      : rowButton("填入下载", () => useLink(record.url));
    const remove = rowButton("删除", () => openRecordsDialog("history", "delete", record.id, label));
    remove.classList.add("danger");
    remove.setAttribute("aria-label", "删除链接 " + label);
    actions.append(edit, use, remove);
    row.append(copy, actions);
    return row;
  }));
}

function openRecordsDialog(kind, action, id, label = "") {
  pendingRecordAction = {kind, action, id};
  const jobs = kind === "jobs";
  let title, detail;
  if (action === "delete") {
    title = jobs ? "删除任务记录" : "删除历史链接";
    detail = "「" + label + "」将从" + (jobs ? "下载队列" : "链接历史") + "移除。已下载文件不会删除。";
  } else if (action === "clear") {
    title = jobs ? "清理已结束的任务" : "清空链接历史";
    detail = jobs ? "删除已完成、失败和已取消的任务记录。等待中和下载中的任务不会受影响。"
      : "删除所有历史链接和别名，不影响已下载文件和任务记录。";
  } else {
    title = jobs ? "下载队列去重" : "链接历史去重";
    detail = jobs ? "同一内容、同一格式、同一保存目录视为重复。优先保留可播放的记录，下载中的任务不处理。"
      : "同一地区的相同 Apple Music 内容只保留最近的一条，并尽量保留已有别名。";
  }
  document.querySelector("#records-dialog-title").textContent = title;
  document.querySelector("#records-dialog-detail").textContent = detail;
  recordsConfirm.textContent = action === "dedupe" ? "确认去重" : action === "clear" ? "确认清理" : "确认删除";
  recordsError.textContent = "";
  recordsDialog.showModal();
}

for (const button of document.querySelectorAll("[data-manage]")) {
  button.addEventListener("click", () => openRecordsDialog(button.dataset.manage, button.dataset.action));
}
document.querySelector("#records-cancel").addEventListener("click", () => recordsDialog.close());
recordsDialog.addEventListener("cancel", event => { if (recordsConfirm.disabled) event.preventDefault(); });
recordsForm.addEventListener("submit", async event => {
  event.preventDefault();
  const {kind, action, id} = pendingRecordAction;
  const cancel = document.querySelector("#records-cancel");
  recordsConfirm.disabled = cancel.disabled = true;
  recordsError.textContent = "";
  try {
    const result = await post("/api/" + kind + "/manage", {action, id, confirm: true});
    await (kind === "jobs" ? refreshJobs() : Promise.all([refreshHistory(), refreshJobs()]));
    const notice = document.querySelector("#" + kind + "-cleanup-message");
    notice.textContent = (result.removed ? "已移除 " + result.removed + " 条记录。" : "没有可移除的记录。") +
      (result.skipped ? " 跳过 " + result.skipped + " 条正在下载或状态有变化的记录。" : "");
    recordsDialog.close();
  } catch (error) {
    recordsError.textContent = error.message;
  } finally {
    recordsConfirm.disabled = cancel.disabled = false;
  }
});

async function refreshHistory() {
  try {
    historyEntries = await request("/api/history");
    renderHistory();
  } catch {
    historyMessage.textContent = "暂时无法读取历史。";
  }
}

function editAlias(record) {
  editing = record.id;
  aliasInput.value = record.alias;
  aliasInput.removeAttribute("aria-invalid");
  aliasMessage.textContent = "";
  aliasDialog.showModal();
  aliasInput.focus();
}

historyFilter.addEventListener("input", renderHistory);
document.querySelector("#cancel-alias").addEventListener("click", () => aliasDialog.close());
aliasForm.addEventListener("submit", async event => {
  event.preventDefault();
  const submit = aliasForm.querySelector('button[type="submit"]');
  const editedId = editing;
  submit.disabled = true;
  try {
    const result = await post("/api/history/" + editedId + "/alias", {alias: aliasInput.value});
    const record = historyEntries.find(item => item.id === editedId);
    if (record) record.alias = result.alias;
    aliasDialog.close();
    renderHistory();
    (historyResults.querySelector('[data-history-id="' + editedId + '"]') || historyFilter).focus();
    await refreshJobs();
  } catch (error) {
    aliasMessage.textContent = error.message;
    aliasInput.setAttribute("aria-invalid", "true");
    aliasInput.focus();
  } finally {
    submit.disabled = false;
  }
});

async function poll(refresh, delay) {
  await refresh();
  setTimeout(() => poll(refresh, delay), typeof delay === "function" ? delay() : delay);
}
function syncNavigation() {
  const hash = window.location.hash;
  const destination = hash.startsWith("#album/") ? "#album" :
    ["#search", "#queue", "#download", "#history"].includes(hash) ||
    (hash === "#source" && window.__AMDL_DESKTOP__ === true) ? hash : "#artist";
  const pane = destination === "#search" ? "#artist" : destination;
  const isArtist = hasArtist && destination === "#artist";
  document.body.classList.toggle("artist-theme", isArtist || destination === "#album");
  document.body.classList.toggle("album-theme", destination === "#album");
  document.body.classList.toggle("source-mode", destination === "#source");
  artistBrowse.hidden = !isArtist;
  searchPanel.hidden = isArtist;
  document.querySelector("#artist-title").textContent = destination === "#search" ? "搜索" : "歌手专辑";
  for (const section of document.querySelectorAll(".workspace > section")) {
    section.hidden = "#" + section.id !== pane;
  }
  for (const item of document.querySelectorAll(".main-nav a")) {
    if (item.hash === (destination === "#album" ? "#artist" : destination)) item.setAttribute("aria-current", "page");
    else item.removeAttribute("aria-current");
  }
  navToggle.setAttribute("aria-expanded", "false");
  if (destination === "#album") loadAlbumDetail(hash);
  else if (isArtist && activeArtist) setArtistPalette(activeArtist, artistAlbums);
  layoutSource();
}
const navToggle = document.querySelector("#nav-toggle");
navToggle.addEventListener("click", () => {
  navToggle.setAttribute("aria-expanded", String(navToggle.getAttribute("aria-expanded") !== "true"));
});
document.querySelector(".main-nav").addEventListener("click", event => {
  if (event.target.closest("a")) navToggle.setAttribute("aria-expanded", "false");
});
window.addEventListener("hashchange", () => {
  syncNavigation();
  window.scrollTo(0, restoreScroll ?? 0);
  restoreScroll = null;
});
syncNavigation();
if (location.hash === "#settings-downloader") {
  loginRequested = true;
  openSettings("downloader");
  fillLoginAccount();
}
poll(refreshStatus, 6000);
poll(refreshJobs, () => jobs.some(job => job.state === "running") || list.querySelector('.job[open][data-media-pending="1"]') ? 1050 : 2400);
refreshHistory();
