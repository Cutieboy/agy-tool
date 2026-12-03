use crate::asar::{repack_asar_in_memory, AsarArchive};
use crate::patcher::{app_backup_dir, local_appdata_dir, ContextMode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tungstenite::Message;

pub const AGY_HUD_JS: &str = include_str!("assets/agy-hud.js");
pub const AGY_HUD_MAIN_JS: &str = include_str!("assets/agy-hud-main.js");

const LEGACY_FILES: &[&str] = &[
    "dist/meter-main.js",
    "dist/meter-core.js",
    "dist/meter-renderer.js",
    "dist/meter-collector.js",
    "dist/attachment_scan.py",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudInstallState {
    NotFound,
    Stock,
    LegacyTopBarInstalled,
    AgyComposerHudInstalled,
}

impl HudInstallState {
    pub fn label(&self) -> &'static str {
        match self {
            HudInstallState::NotFound => "app.asar не найден",
            HudInstallState::Stock => "Исходный файл (HUD не внедрён)",
            HudInstallState::LegacyTopBarInstalled => "Обнаружен старый плагин верхней панели (требуется очистка)",
            HudInstallState::AgyComposerHudInstalled => "Нижний HUD внедрён (слева от Request Review)",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct HudInspection {
    pub asar_path: PathBuf,
    pub bak_path: PathBuf,
    pub asar_exists: bool,
    pub bak_exists: bool,
    pub app_version: String,
    pub state: HudInstallState,
    pub cdp_port: Option<u16>,
    pub error: Option<String>,
}

pub fn antigravity_asar_path() -> PathBuf {
    local_appdata_dir()
        .join("Programs")
        .join("antigravity")
        .join("resources")
        .join("app.asar")
}

pub fn asar_backup_path() -> PathBuf {
    app_backup_dir().join("app.asar.bak")
}

pub fn roam_appdata_dir() -> PathBuf {
    if let Ok(p) = std::env::var("APPDATA") {
        return PathBuf::from(p);
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        return PathBuf::from(home).join("AppData").join("Roaming");
    }
    PathBuf::from("C:/Users/Administrator/AppData/Roaming")
}

pub fn detect_active_cdp_port() -> Option<u16> {
    let port_file = roam_appdata_dir()
        .join("Antigravity")
        .join("DevToolsActivePort");
    let content = fs::read_to_string(port_file).ok()?;
    let first_line = content.lines().next()?.trim();
    let port: u16 = first_line.parse().ok()?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    if TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
        Some(port)
    } else {
        None
    }
}

pub fn inspect_hud_state() -> HudInspection {
    let asar_path = antigravity_asar_path();
    let bak_path = asar_backup_path();
    let legacy_adj_bak = PathBuf::from(format!("{}.bak", asar_path.display()));
    let asar_exists = asar_path.exists();
    let cdp_port = detect_active_cdp_port();

    if !asar_exists {
        return HudInspection {
            asar_path,
            bak_path,
            asar_exists: false,
            bak_exists: false,
            app_version: String::new(),
            state: HudInstallState::NotFound,
            cdp_port,
            error: None,
        };
    }

    match fs::read(&asar_path) {
        Ok(raw) => match AsarArchive::parse(&raw) {
            Ok(arch) => {
                let app_version = arch
                    .extract_file("package.json")
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(String::from))
                    .unwrap_or_else(|| "unknown".to_string());

                let has_agy_hud = arch.lookup_node("dist/agy-hud.js").is_some();
                let has_legacy = arch.lookup_node("dist/meter-renderer.js").is_some();

                let state = if has_agy_hud {
                    HudInstallState::AgyComposerHudInstalled
                } else if has_legacy {
                    HudInstallState::LegacyTopBarInstalled
                } else {
                    HudInstallState::Stock
                };

                let legacy_bak = find_legacy_context_meter_backup(&app_version);
                let bak_exists =
                    bak_path.exists() || legacy_adj_bak.exists() || legacy_bak.is_some();

                HudInspection {
                    asar_path,
                    bak_path,
                    asar_exists: true,
                    bak_exists,
                    app_version,
                    state,
                    cdp_port,
                    error: None,
                }
            }
            Err(e) => {
                let bak_exists = bak_path.exists();
                HudInspection {
                    asar_path,
                    bak_path,
                    asar_exists: true,
                    bak_exists,
                    app_version: String::new(),
                    state: HudInstallState::Stock,
                    cdp_port,
                    error: Some(e),
                }
            }
        },
        Err(e) => {
            let bak_exists = bak_path.exists();
            HudInspection {
                asar_path,
                bak_path,
                asar_exists: true,
                bak_exists,
                app_version: String::new(),
                state: HudInstallState::Stock,
                cdp_port,
                error: Some(format!("Не удалось прочитать app.asar: {}", e)),
            }
        }
    }
}

fn find_legacy_context_meter_backup(version: &str) -> Option<PathBuf> {
    let dir = local_appdata_dir()
        .join("AntigravityContextMeter")
        .join("backups");
    let candidate = dir.join(format!("app-{}-base.asar", version));
    if candidate.exists() {
        return Some(candidate);
    }
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("app-") && n.ends_with("-base.asar"))
                .unwrap_or(false)
            {
                return Some(p);
            }
        }
    }
    None
}

/// Удаляет старые хуки antigravity-context-viewer или agy-hud из dist/utils.js и восстанавливает исходный код
fn sanitize_utils_js(raw_utils: &str) -> String {
    raw_utils
        .replace("try { require(\"./agy-hud-main\"); } catch {}\n", "")
        .replace("try { require(\"./agy-hud-main\"); } catch {}\r\n", "")
        .replace(
            "try { require(\"./meter-main\").ensureProxyEnvironment(process.env); } catch {}\n",
            "",
        )
        .replace(
            "\r\ntry { require(\"./meter-main\").ensureProxyEnvironment(process.env); } catch {}",
            "",
        )
        .replace(
            "\n    try { require(\"./meter-main\").ensureProxyEnvironment(env); } catch {}",
            "",
        )
        .replace(
            "\r\n    try { require(\"./meter-main\").ensureProxyEnvironment(env); } catch {}",
            "",
        )
        .replace("    require(\"./meter-main\").installContextMeter(win);\n", "")
        .replace("    require(\"./meter-main\").installContextMeter(win);\r\n", "")
        .replace("    require(\"./agy-hud-main\").installAgyHud(win);\n", "")
        .replace("    require(\"./agy-hud-main\").installAgyHud(win);\r\n", "")
}

/// Удаляет внедрённый старой версией antigravity-context-viewer contextMeterAPI из dist/preload.js
fn sanitize_preload_js(raw_preload: &str) -> String {
    let marker = "// Context Meter v2: narrow read-only conversation scan API";
    if let Some(idx) = raw_preload.find(marker) {
        let prefix = raw_preload[..idx].trim_end();
        format!("{}\n", prefix)
    } else {
        raw_preload.to_string()
    }
}

/// Гарантирует наличие чистой резервной копии app.asar.bak и возвращает её содержимое
fn ensure_clean_asar_backup(asar_path: &Path, bak_path: &Path) -> Result<Vec<u8>, String> {
    if let Some(parent) = bak_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    if bak_path.exists() {
        let bak_raw = fs::read(bak_path).map_err(|e| format!("Не удалось прочитать резервную копию: {}", e))?;
        let bak_arch = AsarArchive::parse(&bak_raw)?;
        // Если существующий .bak содержит старый плагин, очистить и его
        if bak_arch.lookup_node("dist/meter-renderer.js").is_some()
            || bak_arch.lookup_node("dist/agy-hud.js").is_some()
        {
            let cleaned = build_clean_stock_asar(&bak_raw)?;
            let _ = fs::write(bak_path, &cleaned);
            return Ok(cleaned);
        }
        return Ok(bak_raw);
    }

    let legacy_adj_bak = PathBuf::from(format!("{}.bak", asar_path.display()));
    if legacy_adj_bak.exists() {
        if let Ok(legacy_raw) = fs::read(&legacy_adj_bak) {
            if let Ok(bak_arch) = AsarArchive::parse(&legacy_raw) {
                let out = if bak_arch.lookup_node("dist/meter-renderer.js").is_some()
                    || bak_arch.lookup_node("dist/agy-hud.js").is_some()
                {
                    build_clean_stock_asar(&legacy_raw)?
                } else {
                    legacy_raw
                };
                let _ = fs::write(bak_path, &out);
                return Ok(out);
            }
        }
    }

    let cur_raw = fs::read(asar_path).map_err(|e| format!("Не удалось прочитать текущий app.asar: {}", e))?;
    let cur_arch = AsarArchive::parse(&cur_raw)?;
    let version = cur_arch
        .extract_file("package.json")
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(String::from))
        .unwrap_or_else(|| "unknown".to_string());

    // В первую очередь использовать исходную резервную копию, оставленную AntigravityContextMeter
    if let Some(legacy_base) = find_legacy_context_meter_backup(&version) {
        if let Ok(base_raw) = fs::read(&legacy_base) {
            let _ = fs::write(bak_path, &base_raw);
            return Ok(base_raw);
        }
    }

    // Иначе удалить все хуки из текущего app.asar и сохранить чистую исходную копию в .bak
    let cleaned = build_clean_stock_asar(&cur_raw)?;
    let _ = fs::write(bak_path, &cleaned);
    Ok(cleaned)
}

fn build_clean_stock_asar(source_raw: &[u8]) -> Result<Vec<u8>, String> {
    let arch = AsarArchive::parse(source_raw)?;
    let utils_raw = String::from_utf8(arch.extract_file("dist/utils.js")?)
        .map_err(|e| format!("Ошибка UTF-8 в dist/utils.js: {}", e))?;
    let preload_raw = String::from_utf8(arch.extract_file("dist/preload.js")?)
        .map_err(|e| format!("Ошибка UTF-8 в dist/preload.js: {}", e))?;

    let mut overrides = BTreeMap::new();
    overrides.insert(
        "dist/utils.js".to_string(),
        sanitize_utils_js(&utils_raw).into_bytes(),
    );
    overrides.insert(
        "dist/preload.js".to_string(),
        sanitize_preload_js(&preload_raw).into_bytes(),
    );

    let mut removals: BTreeSet<String> = LEGACY_FILES.iter().map(|s| s.to_string()).collect();
    removals.insert("dist/agy-hud-main.js".to_string());
    removals.insert("dist/agy-hud.js".to_string());

    repack_asar_in_memory(source_raw, &overrides, &removals)
}

/// Записывает новый HUD в app.asar (удаляя старый плагин верхней панели) и внедряет его в работающие окна через CDP
pub fn install_composer_hud() -> Result<Vec<String>, String> {
    let mut logs = Vec::new();
    let asar_path = antigravity_asar_path();
    if !asar_path.exists() {
        return Err(format!("Целевой файл не найден: {}", asar_path.display()));
    }
    let bak_path = asar_backup_path();
    let base_raw = ensure_clean_asar_backup(&asar_path, &bak_path)?;
    logs.push(format!("✔ Подтверждена чистая исходная резервная копия: {}", bak_path.display()));

    let base_arch = AsarArchive::parse(&base_raw)?;
    let clean_utils = sanitize_utils_js(
        &String::from_utf8(base_arch.extract_file("dist/utils.js")?)
            .map_err(|e| e.to_string())?,
    );
    let clean_preload = sanitize_preload_js(
        &String::from_utf8(base_arch.extract_file("dist/preload.js")?)
            .map_err(|e| e.to_string())?,
    );

    let marker = "    void win.loadURL(url);";
    if !clean_utils.contains(marker) {
        return Err("В dist/utils.js не найден якорь win.loadURL(url)".to_string());
    }
    let hook_line = "    require(\"./agy-hud-main\").installAgyHud(win);\n    void win.loadURL(url);";
    let patched_utils = format!(
        "try {{ require(\"./agy-hud-main\"); }} catch {{}}\n{}",
        clean_utils.replacen(marker, hook_line, 1)
    );

    let mut overrides = BTreeMap::new();
    overrides.insert("dist/utils.js".to_string(), patched_utils.into_bytes());
    overrides.insert("dist/preload.js".to_string(), clean_preload.into_bytes());
    overrides.insert(
        "dist/agy-hud-main.js".to_string(),
        AGY_HUD_MAIN_JS.as_bytes().to_vec(),
    );
    overrides.insert(
        "dist/agy-hud.js".to_string(),
        AGY_HUD_JS.as_bytes().to_vec(),
    );

    let removals: BTreeSet<String> = LEGACY_FILES.iter().map(|s| s.to_string()).collect();
    let new_asar = repack_asar_in_memory(&base_raw, &overrides, &removals)?;

    match write_asar_with_rename_fallback(&asar_path, &new_asar) {
        Ok(_) => {
            logs.push(format!(
                "✔ Пакет успешно записан: {} (старый плагин верхней панели удалён, нижний HUD внедрён)",
                asar_path.display()
            ));
        }
        Err(e) => {
            logs.push(format!(
                "⚠ app.asar заблокирован работающим процессом Antigravity ({}). Запись на диск пропущена; выполняется внедрение через CDP. Чтобы сохранить изменения на диск, закройте клиент и повторите операцию.",
                e
            ));
        }
    }

    match hot_inject_via_cdp() {
        Ok(n) if n > 0 => {
            logs.push(format!(
                "⚡ Через CDP обновлены окна: {}. Старый плагин в правом верхнем углу удалён, нижний HUD добавлен слева от Request Review.",
                n
            ));
        }
        Ok(_) => {
            logs.push("ℹ Активная страница чата не найдена. Изменения вступят в силу при следующем запуске Antigravity.".to_string());
        }
        Err(e) => {
            logs.push(format!("ℹ Не удалось подключиться для внедрения через CDP ({}). Изменения вступят в силу после перезапуска клиента.", e));
        }
    }

    Ok(logs)
}

/// Восстанавливает исходный app.asar и немедленно удаляет HUD со страниц через CDP
pub fn restore_stock_asar() -> Result<Vec<String>, String> {
    let mut logs = Vec::new();
    let asar_path = antigravity_asar_path();
    if !asar_path.exists() {
        return Err(format!("Целевой файл не найден: {}", asar_path.display()));
    }
    let bak_path = asar_backup_path();
    let clean_raw = ensure_clean_asar_backup(&asar_path, &bak_path)?;

    match write_asar_with_rename_fallback(&asar_path, &clean_raw) {
        Ok(_) => logs.push(format!("✔ Исходный app.asar восстановлен: {}", asar_path.display())),
        Err(e) => logs.push(format!(
            "⚠ app.asar заблокирован процессом ({}). Закройте клиент и повторите восстановление с записью на диск.",
            e
        )),
    }

    if let Ok(n) = hot_remove_via_cdp() {
        if n > 0 {
            logs.push(format!("⚡ Все компоненты HUD удалены через CDP из работающих окон: {}", n));
        }
    }
    Ok(logs)
}

fn write_asar_with_rename_fallback(target: &Path, data: &[u8]) -> Result<(), String> {
    if fs::write(target, data).is_ok() {
        return Ok(());
    }
    // Windows 下若文件正被 Electron 以 FILE_SHARE_DELETE 打开，尝试先 rename 为临时名再写入新文件
    let stale_tmp = PathBuf::from(format!("{}.stale_running", target.display()));
    let _ = fs::remove_file(&stale_tmp);
    if fs::rename(target, &stale_tmp).is_ok() {
        match fs::write(target, data) {
            Ok(_) => {
                let _ = fs::remove_file(&stale_tmp);
                return Ok(());
            }
            Err(e) => {
                let _ = fs::rename(&stale_tmp, target);
                return Err(e.to_string());
            }
        }
    }
    Err("EBUSY / файл заблокирован другим процессом".to_string())
}

// ============================================================================
// Chrome DevTools Protocol (CDP) 实时热注入与卸载
// ============================================================================

fn fetch_cdp_targets(port: u16) -> Result<Vec<Value>, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(1200))
        .map_err(|e| format!("Не удалось подключиться к порту CDP {}: {}", port, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1000)));

    let req = format!(
        "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        port
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Не удалось отправить запрос CDP: {}", e))?;

    let mut resp = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                resp.extend_from_slice(&buf[..n]);
                if let Some(pos) = resp.windows(4).position(|w| w == b"\r\n\r\n") {
                    let body = &resp[pos + 4..];
                    if let (Some(s), Some(e)) = (
                        body.iter().position(|&b| b == b'['),
                        body.iter().rposition(|&b| b == b']'),
                    ) {
                        if let Ok(parsed) = serde_json::from_slice::<Vec<Value>>(&body[s..=e]) {
                            return Ok(parsed);
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }

    let text = String::from_utf8_lossy(&resp);
    let body = text
        .split_once("\r\n\r\n")
        .map(|x| x.1)
        .unwrap_or(&text)
        .trim();

    let json_start = body.find('[').ok_or("CDP /json/list не вернул массив JSON")?;
    let json_end = body.rfind(']').ok_or("Неполный JSON в ответе CDP /json/list")?;
    serde_json::from_str(&body[json_start..=json_end])
        .map_err(|e| format!("Не удалось разобрать JSON CDP: {}", e))
}

fn eval_js_on_ws(ws_url: &str, expression: &str) -> Result<Value, String> {
    let (mut socket, _resp) =
        tungstenite::connect(ws_url).map_err(|e| format!("Не удалось подключиться к WebSocket: {}", e))?;

    let payload = json!({
        "id": 1,
        "method": "Runtime.evaluate",
        "params": {
            "expression": expression,
            "returnByValue": true,
            "awaitPromise": false
        }
    });
    socket
        .send(Message::Text(payload.to_string()))
        .map_err(|e| format!("Не удалось отправить данные WebSocket: {}", e))?;

    for _ in 0..16 {
        let msg = socket
            .read()
            .map_err(|e| format!("Не удалось прочитать данные WebSocket: {}", e))?;
        if let Message::Text(txt) = msg {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if v.get("id").and_then(|i| i.as_i64()) == Some(1) {
                    let _ = socket.close(None);
                    return Ok(v);
                }
            }
        }
    }
    let _ = socket.close(None);
    Err("Истекло время ожидания ответа Runtime.evaluate".to_string())
}

pub fn detect_configured_ctx_cap() -> u32 {
    let home = crate::patcher::user_home_dir();
    let cfg_path = home.join(".gemini").join("config").join("config.json");
    if let Ok(s) = fs::read_to_string(cfg_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(cw) = v.get("contextWindow").and_then(|x| x.as_str()) {
                return match cw.to_ascii_uppercase().as_str() {
                    "900K" | "1M" => 983040,
                    "512K" => 512000,
                    _ => 0,
                };
            }
        }
    }
    0
}

pub fn set_hud_context_cap_via_cdp(mode: ContextMode) -> Result<usize, String> {
    let cap: u32 = match mode {
        ContextMode::Stock => 0,
        ContextMode::Unlock512K => 512000,
        ContextMode::Unlock900K => 983040,
    };
    let port = detect_active_cdp_port().ok_or("Не найден активный DevToolsActivePort")?;
    let targets = fetch_cdp_targets(port)?;
    let mut updated = 0usize;
    let js = format!(
        "(() => {{ try {{ if ({cap} > 0) localStorage.setItem('agy-hud-ctx-cap', '{cap}'); else localStorage.removeItem('agy-hud-ctx-cap'); globalThis.__AGY_HUD__?.setContextCap?.({cap}); return true; }} catch {{ return false; }} }})()"
    );
    for t in targets {
        let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
        let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let Some(ws_url) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_page && url.starts_with("https://127.0.0.1:") {
            if eval_js_on_ws(ws_url, &js).is_ok() {
                updated += 1;
            }
        }
    }
    Ok(updated)
}

pub fn find_latest_cascade_id_on_disk() -> String {
    let dir = crate::patcher::user_home_dir()
        .join(".gemini")
        .join("antigravity")
        .join("conversations");
    let Ok(rd) = fs::read_dir(dir) else {
        return String::new();
    };
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".db") {
            continue;
        }
        let id = name.trim_end_matches(".db").to_string();
        if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                if best.as_ref().map(|b| mtime > b.0).unwrap_or(true) {
                    best = Some((mtime, id));
                }
            }
        }
    }
    best.map(|b| b.1).unwrap_or_default()
}

pub fn hot_inject_via_cdp() -> Result<usize, String> {
    let port = detect_active_cdp_port().ok_or("Не найден активный DevToolsActivePort")?;
    let targets = fetch_cdp_targets(port)?;
    let cap = detect_configured_ctx_cap();
    let latest_id = find_latest_cascade_id_on_disk();
    let payload_js = format!(
        "(() => {{ try {{ if ({cap} > 0) localStorage.setItem('agy-hud-ctx-cap', '{cap}'); else localStorage.removeItem('agy-hud-ctx-cap'); window.__AGY_LATEST_CASCADE_ID__ = {:?}; }} catch {{}} }})();\n{}",
        latest_id,
        AGY_HUD_JS
    );
    let mut injected = 0usize;

    for t in targets {
        let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
        let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let Some(ws_url) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_page && url.starts_with("https://127.0.0.1:") {
            if eval_js_on_ws(ws_url, &payload_js).is_ok() {
                injected += 1;
            }
        }
    }
    Ok(injected)
}

pub fn set_hud_ctx_text_via_cdp(show: bool) -> Result<usize, String> {
    let port = detect_active_cdp_port().ok_or("Не найден активный DevToolsActivePort")?;
    let targets = fetch_cdp_targets(port)?;
    let mut updated = 0usize;
    let js = format!(
        "(() => {{ try {{ localStorage.setItem('agy-hud-show-ctx-text', '{}'); globalThis.__AGY_HUD__?.setShowContextText?.({}); return true; }} catch {{ return false; }} }})()",
        if show { "1" } else { "0" },
        if show { "true" } else { "false" }
    );
    for t in targets {
        let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
        let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let Some(ws_url) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_page && url.starts_with("https://127.0.0.1:") {
            if eval_js_on_ws(ws_url, &js).is_ok() {
                updated += 1;
            }
        }
    }
    Ok(updated)
}

pub fn hot_remove_via_cdp() -> Result<usize, String> {
    let port = detect_active_cdp_port().ok_or("Не найден активный DevToolsActivePort")?;
    let targets = fetch_cdp_targets(port)?;
    let mut removed = 0usize;
    let cleanup_js = r#"(() => {
        try { globalThis.__AGY_HUD__?.dispose?.(); } catch {}
        try { globalThis.__AGContextMeter?.dispose?.(); } catch {}
        try { document.getElementById('agy-composer-hud')?.remove?.(); } catch {}
        try { document.getElementById('ag-context-meter')?.remove?.(); } catch {}
        try { document.getElementById('ag-wco-spacer')?.remove?.(); } catch {}
        try { document.getElementById('ag-topbar-host-fix')?.remove?.(); } catch {}
        return true;
    })()"#;

    for t in targets {
        let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
        let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let Some(ws_url) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_page && url.starts_with("https://127.0.0.1:") {
            if eval_js_on_ws(ws_url, cleanup_js).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}
