// Credentials are opaque Codex-owned files. Never serialize them into the
// display cache, logs, backups, command line, or the shared workspace index.
pub(crate) mod originals;
use crate::{
    auth, cards,
    platform::{self, Profile},
    recovery, state, workspace,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};
use zeroize::Zeroizing;

const INDEX: &str = "saved-logins.json";
const AUTH: &str = "auth.json";
type Secret = Zeroizing<Vec<u8>>;
pub type Index = BTreeMap<String, String>;

trait Store {
    fn get(&self, key: &str) -> Result<Secret>;
    fn get_optional(&self, key: &str) -> Result<Option<Secret>> {
        self.get(key).map(Some)
    }
    fn set(&self, key: &str, data: &[u8]) -> Result<()>;
    fn verify_saved(&self, key: &str, data: &[u8]) -> Result<bool> {
        Ok(self.get(key)?.as_slice() == data)
    }
    fn remove(&self, key: &str) -> Result<()>;
}

#[derive(Debug)]
pub(crate) struct MissingCopy;
impl std::fmt::Display for MissingCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("缺少本机副本，请刷新并检查当前工作区。")
    }
}
impl std::error::Error for MissingCopy {}

struct FileStore {
    root: std::path::PathBuf,
}

impl FileStore {
    fn new(p: &Profile) -> Result<Self> {
        let root = p.vault.join("saved-logins");
        platform::private_dir(&root)?;
        Ok(Self { root })
    }

    fn path(&self, key: &str) -> std::path::PathBuf {
        self.root.join(format!("{key}.auth"))
    }
}

impl Store for FileStore {
    fn get(&self, key: &str) -> Result<Secret> {
        let path = self.path(key);
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => anyhow::Error::new(MissingCopy),
                std::io::ErrorKind::PermissionDenied => {
                    anyhow::anyhow!("本机文件访问被拒绝，请检查权限。")
                }
                _ => anyhow::anyhow!("无法安全打开本机文件，请检查文件类型和权限。"),
            })?;
        let meta = file.metadata()?;
        ensure!(
            private_copy(&meta),
            "本机文件权限、类型或大小异常，已停止读取。"
        );
        let mut data = Zeroizing::new(Vec::with_capacity(meta.len().min(1024 * 1024) as usize));
        file.take(1024 * 1024 + 1).read_to_end(&mut data)?;
        ensure!(
            !data.is_empty() && data.len() <= 1024 * 1024,
            "本机文件内容为空或过大。"
        );
        Ok(data)
    }

    fn get_optional(&self, key: &str) -> Result<Option<Secret>> {
        let path = self.path(key);
        if !path.try_exists()? {
            return Ok(None);
        }
        self.get(key).map(Some)
    }

    fn set(&self, key: &str, data: &[u8]) -> Result<()> {
        ensure!(
            !data.is_empty() && data.len() <= 1024 * 1024,
            "登录文件无效"
        );
        let path = self.path(key);
        ensure!(
            metadata_state(&path) != LocalCopy::Unavailable,
            "本机文件状态异常，已停止覆盖。"
        );
        platform::atomic(&path, data)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        let path = self.path(key);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

fn valid(id: &str) -> bool {
    id != state::OUT && state::valid_owner(id)
}
fn key(p: &Profile, id: &str) -> Result<String> {
    ensure!(valid(id), "账号标识无效");
    Ok(format!(
        "{}.{}",
        platform::hash(p.vault.as_os_str().as_encoded_bytes()),
        id
    ))
}

pub fn index(p: &Profile) -> Result<Index> {
    let path = p.vault.join(INDEX);
    if !path.try_exists()? {
        return Ok(Index::new());
    }
    let items: Index = platform::read(&path)?;
    ensure!(items.keys().all(|id| valid(id)), "本机登录索引损坏");
    Ok(items)
}

/// Metadata only. The UI never opens saved records during painting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCopy {
    Present,
    Missing,
    Unavailable,
}

pub type Copies = BTreeMap<String, LocalCopy>;

fn private_copy(m: &fs::Metadata) -> bool {
    m.is_file()
        && m.nlink() == 1
        && m.mode() & 0o077 == 0
        && m.mode() & 0o400 != 0
        && (1..=1024 * 1024).contains(&m.len())
}
fn metadata_state(path: &Path) -> LocalCopy {
    match fs::symlink_metadata(path) {
        Ok(m) if private_copy(&m) => LocalCopy::Present,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => LocalCopy::Missing,
        _ => LocalCopy::Unavailable,
    }
}

fn local_state(p: &Profile, id: &str) -> LocalCopy {
    let Ok(k) = key(p, id) else {
        return LocalCopy::Unavailable;
    };
    let root = p.vault.join("saved-logins");
    match fs::symlink_metadata(&root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => LocalCopy::Missing,
        Ok(m) if m.is_dir() && m.mode() & 0o077 == 0 => {
            metadata_state(&FileStore { root }.path(&k))
        }
        _ => LocalCopy::Unavailable,
    }
}

pub fn copies(p: &Profile, index: &Index) -> Copies {
    index
        .keys()
        .map(|id| (id.clone(), local_state(p, id)))
        .collect()
}

pub fn preflight(p: &Profile, target: &str) -> Result<()> {
    check_file_mode(p)?;
    ensure!(index(p)?.contains_key(target), "账号列表已变化，请刷新");
    match local_state(p, target) {
        LocalCopy::Present => (),
        LocalCopy::Missing => bail!("本机缺少登录副本，请先更新登录"),
        LocalCopy::Unavailable => bail!("无法安全读取登录副本，请检查文件和权限"),
    }
    ensure!(
        !recovery::history(p)?.iter().any(recovery::Record::pending),
        "请先处理未完成的工作区操作"
    );
    let desktop = p.json().try_exists()?;
    ensure!(
        desktop == p.db().try_exists()?,
        "桌面状态不完整，请核对工作区路径"
    );
    // Validate each side independently. A marker mismatch is repairable.
    if desktop {
        state::json(&platform::read(&p.json())?).context("无法核对共享 JSON")?;
        state::database(&state::open(&p.db(), false)?).context("无法核对本机 SQLite")?;
    }
    Ok(())
}

fn check_file_mode(p: &Profile) -> Result<()> {
    ensure!(!p.demo(), "示例模式不操作真实登录");
    workspace::ensure_paths(&p.home, &p.sqlite_home)?;
    let config = p.home.join("config.toml");
    if config.try_exists()? {
        let cfg: toml::Table = toml::from_str(&fs::read_to_string(config)?)
            .map_err(|_| anyhow::anyhow!("无法核对 Codex 认证存储配置"))?;
        if let Some(value) = cfg.get("cli_auth_credentials_store") {
            ensure!(
                value.as_str() == Some("file"),
                "此工作区未使用 file 认证存储，已停止操作"
            );
        }
    }
    Ok(())
}

fn lock(p: &Profile) -> Result<(File, File)> {
    check_file_mode(p)?;
    p.write_lock()
}

fn read(p: &Profile) -> Result<Option<Secret>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p.home.join(AUTH))
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("无法安全读取当前登录"),
    };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o077 == 0,
        "认证文件不是独立的私有文件，请先检查权限"
    );
    let mut data = Zeroizing::new(Vec::with_capacity(meta.len().min(1024 * 1024) as usize));
    file.take(1024 * 1024 + 1).read_to_end(&mut data)?;
    ensure!(
        !data.is_empty() && data.len() <= 1024 * 1024,
        "登录文件无效"
    );
    Ok(Some(data))
}

fn identity(list: &auth::Inventory) -> Result<&str> {
    list.desktop_owner
        .as_deref()
        .filter(|id| valid(id))
        .context("未确认 ChatGPT 登录及工作区，请刷新后重试")
}
// A digest is only a performance hint for a login already confirmed against
// the local saved-login file. Never authorize a switch or an export from this hint.
fn confirmed(p: &Profile, item: &str, data: &[u8]) -> bool {
    p.confirmed_login.lock().is_ok_and(|cached| {
        cached
            .as_ref()
            .is_some_and(|(key, hash)| key == item && *hash == platform::hash(data))
    })
}

fn remember_verified(p: &Profile, item: &str, data: &[u8]) {
    if let Ok(mut cached) = p.confirmed_login.lock() {
        *cached = Some((item.to_owned(), platform::hash(data)));
    }
}

fn invalidate(p: &Profile, item: &str) {
    if let Ok(mut cached) = p.confirmed_login.lock()
        && cached.as_ref().is_some_and(|(key, _)| key == item)
    {
        *cached = None;
    }
}

fn put(store: &impl Store, p: &Profile, list: &auth::Inventory, data: &[u8]) -> Result<()> {
    let owner = identity(list)?;
    let name = list
        .sessions
        .iter()
        .find(|s| s.active && s.owner.as_deref() == Some(owner))
        .context("当前账号标识不明确")?;
    let label = if name.name.contains('@') {
        cards::mask(&name.name)
    } else {
        state::short(owner)
    };
    let k = key(p, owner)?;
    let mut items = index(p)?;
    invalidate(p, &k);
    store.set(&k, data)?;
    ensure!(
        store.get(&k)?.as_slice() == data,
        "本机私有登录库回读校验失败"
    );
    items.insert(owner.to_owned(), label);
    platform::save(&p.vault.join(INDEX), &items)?;
    cards::record_expiry(p, owner, subscription_expiry(data, owner))?;
    remember_verified(p, &k, data);
    Ok(())
}

// Metadata is for display only. Never use JWT fields for login authorization.
fn subscription_expiry(data: &[u8], owner: &str) -> Option<i64> {
    let doc: Value = serde_json::from_slice(data).ok()?;
    let claims = jwt_payload(doc["tokens"]["id_token"].as_str()?)?;
    let info = &claims["https://api.openai.com/auth"];
    let ids = [
        info["chatgpt_user_id"].as_str()?,
        info["chatgpt_account_id"].as_str()?,
    ];
    if platform::hash(&serde_json::to_vec(&ids).ok()?) != owner {
        return None;
    }
    Some(
        info["chatgpt_subscription_active_until"]
            .as_str()?
            .parse::<jiff::Timestamp>()
            .ok()?
            .as_second(),
    )
}

fn remove(store: &impl Store, p: &Profile, owner: &str) -> Result<()> {
    let mut items = index(p)?;
    if items.remove(owner).is_some() {
        let k = key(p, owner)?;
        invalidate(p, &k);
        store.remove(&k)?;
        platform::save(&p.vault.join(INDEX), &items)?;
    }
    Ok(())
}
pub fn forget(p: &Profile, owner: &str) -> Result<()> {
    ensure!(!p.demo(), "示例模式不操作真实登录");
    let _lock = p.lock()?;
    cards::change(p, owner, |v| v.manual = true)?;
    remove(&FileStore::new(p)?, p, owner)
}

pub fn delete(p: &Profile, owner: &str, clear: bool) -> Result<()> {
    ensure!(!p.demo() && valid(owner), "无法删除该账号");
    let _locks = if clear {
        let (local, shared) = p.write_lock()?;
        (local, Some(shared))
    } else {
        (p.lock()?, None)
    };
    let store = FileStore::new(p)?;
    delete_locked(p, owner, clear, &store, &auth::inventory)
}

fn delete_locked(
    p: &Profile,
    owner: &str,
    clear: bool,
    store: &impl Store,
    inspect: &impl Fn(&Profile) -> Result<auth::Inventory>,
) -> Result<()> {
    ensure!(valid(owner), "账号标识无效");
    let _ = cards::preferences(p)?;
    let _ = index(p)?;
    let _ = cards::read(p)?;
    if clear {
        let list = inspect(p)?;
        ensure!(
            list.sessions.is_empty() || list.desktop_owner.is_some(),
            "无法确认当前登录，请刷新后重试"
        );
        ensure!(
            list.desktop_owner.as_deref() != Some(owner),
            "请先切换到其他账号或退出登录，再清除该账号"
        );
        recovery::delete_owner(p, owner)?;
    }
    let cleanup = || -> Result<()> {
        remove(store, p, owner)?;
        crate::catalog::set_alias_locked(p, owner, "")?;
        cards::remove_locked(p, owner)?;
        cards::change(p, owner, |v| {
            *v = cards::Preference {
                hidden: true,
                manual: true,
                ..Default::default()
            }
        })
    };
    cleanup().context(if clear {
        "桌面记录已处理，本机卡片清理未完成，请重试"
    } else {
        "本机卡片清理未完成，请重试"
    })
}

fn stage() -> Result<(tempfile::TempDir, Profile)> {
    let temp = tempfile::Builder::new().prefix("cwr-login-").tempdir()?;
    let root = temp.path().canonicalize()?;
    platform::private_dir(&root)?;
    platform::atomic(
        &root.join("config.toml"),
        b"cli_auth_credentials_store = \"file\"\n",
    )?;
    let profile = Profile::local_with_sqlite(Some(root.clone()), Some(root))?;
    Ok((temp, profile))
}

// Enrolling a new account never logs out the running account. A failed or
// cancelled browser flow only affects the private temporary CODEX_HOME.
pub fn add(p: &Profile, control: &auth::Control, expected: Option<&str>) -> Result<()> {
    check_file_mode(p)?;
    let (_dir, staged) = stage()?;
    auth::login(&staged, control)?;
    ensure!(!control.cancelled(), "已取消登录");
    let list = auth::inventory(&staged)?;
    let owner = identity(&list)?;
    ensure!(
        expected.is_none_or(|id| id == owner),
        "浏览器登录的账号与所选卡片不同，已取消保存"
    );
    let data = read(&staged)?.context("未获得可保存的登录")?;
    {
        let _lock = p.lock()?;
        ensure!(!control.cancelled(), "已取消登录");
        put(&FileStore::new(p)?, p, &list, &data)?;
        cards::change(p, owner, |v| {
            v.manual = false;
            v.hidden = false;
        })?;
    }
    let _ = cards::remember(p, &list);
    Ok(())
}

fn snapshot(
    p: &Profile,
    inspect: &impl Fn(&Profile) -> Result<auth::Inventory>,
) -> Result<(auth::Inventory, Option<Secret>)> {
    let before = read(p)?;
    let list = inspect(p)?;
    ensure!(before == read(p)?, "登录已变化，请刷新后重试");
    if before.is_some() {
        identity(&list)?;
    } else {
        ensure!(
            list.sessions.is_empty(),
            "当前登录由其他认证存储管理，不能覆盖"
        );
    }
    Ok((list, before))
}

pub fn save(p: &Profile, expected: &str) -> Result<()> {
    let _lock = lock(p)?;
    let (list, data) = snapshot(p, &auth::inventory)?;
    ensure!(identity(&list)? == expected, "登录已变化，请刷新");
    put(
        &FileStore::new(p)?,
        p,
        &list,
        &data.context("没有可保存的登录")?,
    )?;
    cards::change(p, expected, |v| {
        v.manual = false;
        v.hidden = false;
    })
}

/// Save a login that the user just created in Codex. This is intentionally
/// best-effort for refreshes, so a local vault error never logs the user out.
pub fn auto_save_current(p: &Profile, list: &auth::Inventory) -> Result<bool> {
    if p.demo() {
        return Ok(false);
    }
    let Some(owner) = list.desktop_owner.as_deref().filter(|id| valid(id)) else {
        return Ok(false);
    };
    let _lock = lock(p)?;
    let store = FileStore::new(p)?;
    auto_save_locked(p, owner, &store, &auth::inventory)
}

fn auto_save_locked(
    p: &Profile,
    owner: &str,
    store: &impl Store,
    inspect: &impl Fn(&Profile) -> Result<auth::Inventory>,
) -> Result<bool> {
    if cards::preferences(p)?
        .get(owner)
        .is_some_and(|v| v.hidden || v.manual)
    {
        return Ok(false);
    }
    let k = key(p, owner)?;
    let indexed = index(p)?.contains_key(owner);
    if indexed
        && let Some(data) = read(p)?
        && confirmed(p, &k, &data)
    {
        cards::record_expiry(p, owner, subscription_expiry(&data, owner))?;
        return Ok(false);
    }
    let (list, data) = snapshot(p, inspect)?;
    ensure!(identity(&list)? == owner, "登录已变化，暂未保存，请刷新");
    let data = data.context("没有可保存的登录")?;
    // A denied read is not evidence that the item is missing or stale.
    if indexed
        && store
            .get_optional(&k)?
            .is_some_and(|saved| saved.as_slice() == data.as_slice())
    {
        cards::record_expiry(p, owner, subscription_expiry(&data, owner))?;
        remember_verified(p, &k, &data);
        return Ok(false);
    }
    put(store, p, &list, &data)?;
    Ok(true)
}

fn secret_for_owner(p: &Profile, owner: &str) -> Result<Secret> {
    ensure!(valid(owner), "账号标识无效");
    let active = auth::inventory(p).ok().and_then(|list| list.desktop_owner);
    if active.as_deref() == Some(owner)
        && let Some(data) = read(p)?
    {
        return Ok(data);
    }
    FileStore::new(p)?.get(&key(p, owner)?)
}

/// Export the exact Codex auth.json or the documented Sub2API OpenAI OAuth
/// envelope. The caller explicitly selected the destination, so this is the
/// only path where opaque credentials leave the local saved-login vault.
pub fn export(p: &Profile, owner: &str, sub2api: bool, destination: &Path) -> Result<()> {
    ensure!(!p.demo(), "示例模式没有真实登录可导出");
    ensure!(destination.is_absolute(), "导出路径必须是绝对路径");
    ensure!(destination != p.home.join(AUTH), "不能覆盖当前 auth.json");
    ensure!(
        !destination.starts_with(&p.home),
        "导出文件不能放在共享 CODEX_HOME 内"
    );
    let data = secret_for_owner(p, owner)?;
    let output = export_data(&data, owner, sub2api)?;
    let parent = destination.parent().context("导出路径无效")?;
    ensure!(parent.is_dir(), "导出目录不存在");
    platform::atomic(destination, &output)?;
    fs::set_permissions(destination, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn export_data(data: &[u8], owner: &str, sub2api: bool) -> Result<Vec<u8>> {
    if sub2api {
        let auth: Value = serde_json::from_slice(data).context("当前登录不是有效的 Codex JSON")?;
        let tokens = auth
            .get("tokens")
            .and_then(Value::as_object)
            .context("当前登录没有 OAuth tokens，无法生成 Sub2API JSON")?;
        let mut credentials = serde_json::Map::new();
        for field in ["access_token", "refresh_token", "id_token", "account_id"] {
            if let Some(value) = tokens.get(field).filter(|v| v.is_string()) {
                credentials.insert(field.to_owned(), value.clone());
            }
        }
        ensure!(
            credentials.get("access_token").is_some(),
            "当前登录没有 access_token"
        );
        let access_claims = credentials
            .get("access_token")
            .and_then(Value::as_str)
            .and_then(jwt_payload);
        let id_claims = credentials
            .get("id_token")
            .and_then(Value::as_str)
            .and_then(jwt_payload);
        let email = claim_string(id_claims.as_ref(), &["email"]).or_else(|| {
            claim_string(
                id_claims.as_ref(),
                &["https://api.openai.com/profile", "email"],
            )
        });
        let auth_claims = claim_object(id_claims.as_ref(), "https://api.openai.com/auth");
        let account_id = credentials
            .get("account_id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| claim_string(auth_claims, &["chatgpt_account_id"]));
        let user_id = claim_string(auth_claims, &["chatgpt_user_id"]);
        let plan_type = claim_string(auth_claims, &["chatgpt_plan_type"]);
        let organization_id = auth_claims
            .and_then(|value| value.get("organizations"))
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("id"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let client_id = id_claims.as_ref().and_then(|value| {
            value
                .get("aud")
                .and_then(|aud| aud.as_str().or_else(|| aud.as_array()?.first()?.as_str()))
        });
        let token_expiry = access_claims
            .as_ref()
            .and_then(|value| value.get("exp"))
            .and_then(Value::as_i64)
            .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
            .map(|timestamp| timestamp.to_string());
        let subscription_expiry = claim_string(auth_claims, &["chatgpt_subscription_active_until"]);
        insert_string(&mut credentials, "expires_at", token_expiry);
        insert_string(&mut credentials, "email", email.clone());
        insert_string(&mut credentials, "chatgpt_account_id", account_id);
        insert_string(
            &mut credentials,
            "client_id",
            client_id.map(ToOwned::to_owned),
        );
        insert_string(&mut credentials, "chatgpt_user_id", user_id);
        insert_string(&mut credentials, "organization_id", organization_id);
        insert_string(&mut credentials, "plan_type", plan_type);
        insert_string(
            &mut credentials,
            "subscription_expires_at",
            subscription_expiry,
        );
        let name = email
            .map(|email| format!("oauth---{email}"))
            .unwrap_or_else(|| format!("oauth---{}", cards::mask(owner)));
        Ok(serde_json::to_vec_pretty(&serde_json::json!({
            "type": "sub2api-data",
            "version": 1,
            "exported_at": jiff::Timestamp::now().to_string(),
            "proxies": [],
            "accounts": [{
                "name": name,
                "platform": "openai",
                "type": "oauth",
                "credentials": credentials,
                "extra": {
                    "openai_long_context_billing_enabled": false,
                    "openai_oauth_responses_websockets_v2_enabled": false,
                    "openai_oauth_responses_websockets_v2_mode": "off"
                },
                "concurrency": 10,
                "priority": 1,
                "rate_multiplier": 1,
                "auto_pause_on_expired": true
            }]
        }))?)
    } else {
        Ok(data.to_vec())
    }
}

fn jwt_payload(token: &str) -> Option<Value> {
    let encoded = token.split('.').nth(1)?;
    let bytes = decode_base64_url(encoded)?;
    serde_json::from_slice(&bytes).ok()
}

fn decode_base64_url(input: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0_u32;
    let mut bits = 0_u8;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            if bits > 0 {
                buffer &= (1_u32 << bits) - 1;
            } else {
                buffer = 0;
            }
        }
    }
    Some(output)
}

fn claim_object<'a>(claims: Option<&'a Value>, namespace: &str) -> Option<&'a Value> {
    claims?.get(namespace)
}

fn claim_string(claims: Option<&Value>, path: &[&str]) -> Option<String> {
    let mut value = claims?;
    for part in path {
        value = value.get(*part)?;
    }
    value.as_str().map(ToOwned::to_owned)
}

fn insert_string(map: &mut serde_json::Map<String, Value>, key: &str, value: Option<String>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), Value::String(value));
    }
}

pub fn switch(p: &Profile, target: &str, previous: Option<&str>) -> Result<bool> {
    p.check_process()?;
    let _lock = lock(p)?;
    switch_with(
        p,
        target,
        previous,
        &FileStore::new(p)?,
        &auth::inventory,
        &auth::validate_session,
    )
}

fn switch_with(
    p: &Profile,
    target: &str,
    previous: Option<&str>,
    store: &impl Store,
    inspect: &impl Fn(&Profile) -> Result<auth::Inventory>,
    validate: &impl Fn(&Profile, &str) -> Result<()>,
) -> Result<bool> {
    recovery::ready(p)?;
    let desktop = p.json().try_exists()?;
    ensure!(
        desktop == p.db().try_exists()?,
        "JSON 或本机 SQLite 缺失，请先核对工作区路径"
    );
    let k = key(p, target)?;
    ensure!(index(p)?.contains_key(target), "该账号未保存登录，请先授权");
    let (active, old) = snapshot(p, inspect)?;
    ensure!(
        active.desktop_owner.as_deref() == previous,
        "其他设备已更改登录，请刷新后重试"
    );
    ensure!(previous != Some(target), "已经是当前账号");
    let saved = store.get(&k)?;
    let (_dir, staged) = stage()?;
    platform::atomic(&staged.home.join(AUTH), &saved)?;
    // A usage check can rotate the target login. Persist its newest file
    // before activating it, including when a transient network error occurs.
    let result = validate(&staged, target);
    let fresh = read(&staged)?.context("已保存的登录失效，请重新授权")?;
    if fresh != saved {
        ensure!(
            inspect(&staged)?.desktop_owner.as_deref() == Some(target),
            "刷新登录后账号不一致，已停止切换"
        );
        store.set(&k, &fresh)?;
        ensure!(store.get(&k)? == fresh, "刷新后的登录保存失败，已停止切换");
    }
    result?;
    if let Some(data) = &old
        && !cards::preferences(p)?
            .get(identity(&active)?)
            .is_some_and(|v| v.manual || v.hidden)
    {
        let owner = identity(&active)?;
        let old_key = key(p, owner)?;
        // Recheck the outgoing login before replacing the only live file. An
        // item can be removed outside the app even after a verified refresh.
        let saved = index(p)?.contains_key(owner)
            && store
                .verify_saved(&old_key, data)
                .context("无法核对原登录，请在当前卡片上点击「更新登录」后再切换")?;
        if !saved {
            put(store, p, &active, data)?;
        }
    }
    p.check_process()?;
    ensure!(read(p)? == old, "切换前检测到登录变化，请刷新");
    let path = p.home.join(AUTH);
    let outcome = (|| -> Result<()> {
        platform::atomic(&path, &fresh)?;
        let verify = || -> Result<String> {
            let list = inspect(p)?;
            ensure!(read(p)?.as_ref() == Some(&fresh), "登录已被其他进程修改");
            Ok(identity(&list)?.to_owned())
        };
        ensure!(verify()? == target, "切换后未能确认目标账号");
        if desktop {
            recovery::sync_owner(p, target, verify).context("同步桌面账号失败")?;
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        let live = read(p)?;
        if live == old {
            return Err(error);
        }
        ensure!(
            live.as_ref() == Some(&fresh),
            "登录已被其他进程修改，已停止回滚，请刷新"
        );
        if let Some(before) = old {
            platform::atomic(&path, &before)?;
        } else {
            fs::remove_file(path)?;
        }
        bail!("切换失败，已还原原登录。{error:#}");
    }
    remember_verified(p, &k, &fresh);
    Ok(desktop)
}

pub fn logout(p: &Profile, entry: &workspace::WorkspaceEntry) -> Result<()> {
    p.check_process()?;
    let _lock = p.write_lock()?;
    let list = auth::inventory(p)?;
    workspace::logout(entry)?;
    if let Some(id) = list.desktop_owner {
        remove(&FileStore::new(p)?, p, &id).context("CLI 已退出，请手动移除卡片上的本机登录")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        os::unix::fs::PermissionsExt,
    };
    #[derive(Default)]
    struct Fake {
        entries: RefCell<BTreeMap<String, Vec<u8>>>,
        denied: Cell<bool>,
        deny_read: Cell<bool>,
        reads: Cell<usize>,
        writes: Cell<usize>,
    }
    impl Store for Fake {
        fn get(&self, k: &str) -> Result<Secret> {
            self.reads.set(self.reads.get() + 1);
            ensure!(!self.deny_read.get(), "read denied");
            Ok(Zeroizing::new(
                self.entries.borrow().get(k).context("missing")?.clone(),
            ))
        }
        fn set(&self, k: &str, d: &[u8]) -> Result<()> {
            self.writes.set(self.writes.get() + 1);
            ensure!(!self.denied.get(), "locked");
            self.entries.borrow_mut().insert(k.to_owned(), d.to_vec());
            Ok(())
        }
        fn remove(&self, k: &str) -> Result<()> {
            self.entries.borrow_mut().remove(k);
            Ok(())
        }
    }
    fn owner(name: &str) -> String {
        platform::hash(name.as_bytes())
    }
    fn account(name: &str) -> auth::Inventory {
        auth::Inventory {
            desktop_owner: Some(owner(name)),
            sessions: vec![auth::Session {
                active: true,
                name: format!("{name}@example.org"),
                owner: Some(owner(name)),
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    fn inspect(p: &Profile) -> Result<auth::Inventory> {
        let Some(bytes) = read(p)? else {
            return Ok(auth::Inventory::default());
        };
        Ok(account(
            std::str::from_utf8(&bytes)?
                .split_once('/')
                .context("invalid")?
                .0,
        ))
    }
    fn validate(p: &Profile, expected: &str) -> Result<()> {
        ensure!(identity(&inspect(p)?)? == expected, "wrong");
        Ok(())
    }
    fn fixture() -> (Profile, Fake) {
        let p = Profile::example().unwrap();
        let store = Fake::default();
        platform::private_dir(&p.vault).unwrap();
        platform::atomic(&p.home.join(AUTH), b"one/private-v1").unwrap();
        put(&store, &p, &account("two"), b"two/private-v1").unwrap();
        put(&store, &p, &account("three"), b"three/private-v1").unwrap();
        (p, store)
    }

    #[test]
    fn listing_is_read_only_and_distinguishes_missing_and_unsafe_files() {
        let p = Profile::example().unwrap();
        let id = owner("sample");
        let root = p.vault.join("saved-logins");
        assert_eq!(local_state(&p, &id), LocalCopy::Missing);
        assert!(!root.exists());
        let store = FileStore::new(&p).unwrap();
        let k = key(&p, &id).unwrap();
        let path = store.path(&k);
        store.set(&k, b"sample").unwrap();
        assert_eq!(local_state(&p, &id), LocalCopy::Present);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(local_state(&p, &id), LocalCopy::Unavailable);
        assert!(store.set(&k, b"overwrite").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"sample");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(root.join("absent"), &path).unwrap();
        assert_eq!(local_state(&p, &id), LocalCopy::Unavailable);
        assert!(!store.get(&k).unwrap_err().is::<MissingCopy>());
    }

    #[test]
    fn preflight_rejects_missing_or_partial_state_without_writing() {
        let (dir, mut p) = stage().unwrap();
        p.vault = dir.path().join("test-local");
        let store = FileStore::new(&p).unwrap();
        let id = owner("test");
        platform::save(
            &p.vault.join(INDEX),
            &Index::from([(id.clone(), "sample".into())]),
        )
        .unwrap();
        assert!(preflight(&p, &id).unwrap_err().to_string().contains("缺少"));
        store.set(&key(&p, &id).unwrap(), b"fixture").unwrap();
        preflight(&p, &id).unwrap();
        platform::atomic(&p.json(), b"{}").unwrap();
        assert!(
            preflight(&p, &id)
                .unwrap_err()
                .to_string()
                .contains("不完整")
        );
        assert!(!p.db().exists() && !p.home.join(AUTH).exists());
    }
    #[test]
    fn file_store_round_trip_uses_private_permissions() {
        let p = Profile::example().unwrap();
        let store = FileStore::new(&p).unwrap();
        let key = "test-login";
        store.set(key, b"synthetic fixture").unwrap();
        let path = store.path(key);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(store.get(key).unwrap().as_slice(), b"synthetic fixture");
        store.remove(key).unwrap();
        assert!(!path.exists());
    }

    const SAMPLE: &str = r"sample@example.invalid---- space in password ----https\://factor.example.invalid/mock----https\://mail.example.invalid/inbox?a=one%40two&b=demo";
    #[test]
    fn original_record_parser_preserves_password_and_only_unescapes_schemes() {
        let fields = originals::parse(&format!("{}\u{a0}", SAMPLE)).unwrap();
        assert_eq!(fields[0], "sample@example.invalid");
        assert_eq!(fields[1], " space in password ");
        assert_eq!(fields[2], "https://factor.example.invalid/mock");
        assert_eq!(
            fields[3],
            "https://mail.example.invalid/inbox?a=one%40two&b=demo"
        );
        for text in [
            "a----mock-password----b",
            "a----mock-password--------https://example.invalid",
            "a----mock-password----2fa----file:///example.invalid",
            "a----mock-password----2fa----https://example.invalid----extra",
            "a----mock-password----2fa----https://example.invalid\nsecond",
        ] {
            let error = originals::parse(text).unwrap_err();
            assert!(!format!("{error:#}").contains("mock-password"));
        }
        assert!(originals::parse("user----test----mock-seed----https://example.invalid").is_ok());
    }

    #[test]
    fn original_records_isolate_secrets_allow_individual_updates_and_reject_stale_operations() {
        use originals::{Reply, Request};
        let (p, store) = fixture();
        let initial = store.entries.borrow().clone();
        let before = read(&p).unwrap();
        let send = |request| originals::execute(&p, request, &store);
        assert!(originals::run(&p, Request::List).is_err());
        let fields = originals::parse(SAMPLE).unwrap();
        let Reply::List(entries) = send(Request::Save(None, fields.clone())).unwrap() else {
            panic!()
        };
        let first = entries[0].clone();
        let Reply::List(entries) = send(Request::Save(None, fields.clone())).unwrap() else {
            panic!()
        };
        let second = entries[0].clone();
        assert_eq!(entries.len(), 2);
        let reads = store.reads.get();
        assert!(matches!(send(Request::List), Ok(Reply::List(_))));
        assert_eq!(store.reads.get(), reads);
        assert!(index(&p).unwrap().len() == 2);
        let file = p.vault.join("original-account-index.json");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("s***e@***"));
        for secret in ["sample", "example.invalid", "password", "inbox", "factor"] {
            assert!(!text.contains(secret));
        }
        assert_eq!(
            fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!p.home.join("original-account-index.json").exists());
        let Reply::Open(_, mut opened) = send(Request::Open(first.clone())).unwrap() else {
            panic!()
        };
        assert!(opened == fields);
        opened[1] = "changed".into();
        let Reply::List(updated) =
            send(Request::Save(Some(first.clone()), opened.clone())).unwrap()
        else {
            panic!()
        };
        assert!(send(Request::Delete(first)).is_err());
        let Reply::Open(_, fresh) = send(Request::Open(updated[1].clone())).unwrap() else {
            panic!()
        };
        assert!(fresh == opened);
        send(Request::Delete(updated[1].clone())).unwrap();
        let Reply::Open(_, other) = send(Request::Open(second.clone())).unwrap() else {
            panic!()
        };
        assert!(other == fields);
        send(Request::Delete(second)).unwrap();
        assert!(*store.entries.borrow() == initial);
        assert!(read(&p).unwrap() == before);
    }

    #[test]
    fn original_store_failure_leaves_no_plaintext_fallback_or_phantom_record() {
        use originals::{Reply, Request};
        let (p, store) = fixture();
        store.denied.set(true);
        let data = originals::parse(SAMPLE).unwrap();
        assert!(originals::execute(&p, Request::Save(None, data), &store).is_err());
        assert!(!p.vault.join("original-account-index.json").exists());
        assert!(
            matches!(originals::execute(&p,Request::List,&store),Ok(Reply::List(items)) if items.is_empty())
        );
    }

    #[test]
    #[ignore = "Round trip one synthetic four-field note using a disposable local profile"]
    fn native_original_record() -> Result<()> {
        use originals::{Reply, Request};
        let (_dir, mut p) = stage()?;
        p.vault = p.home.join("test-only");
        let fields = originals::parse(SAMPLE)?;
        let Reply::List(rows) = originals::run(&p, Request::Save(None, fields.clone()))? else {
            bail!("missing list")
        };
        let row = rows[0].clone();
        let result = originals::run(&p, Request::Open(row.clone()));
        let deleted = originals::run(&p, Request::Delete(row))?;
        ensure!(
            matches!(deleted,Reply::List(rows) if rows.is_empty()),
            "cleanup failed"
        );
        ensure!(
            matches!(result?,Reply::Open(_,data) if data==fields),
            "record mismatch"
        );
        Ok(())
    }

    #[test]
    fn subscription_date_requires_matching_user_and_workspace() {
        let data=serde_json::to_vec(&serde_json::json!({"tokens":{"id_token":"demo.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF91c2VyX2lkIjoidGVzdCIsImNoYXRncHRfYWNjb3VudF9pZCI6ImV4YW1wbGUiLCJjaGF0Z3B0X3N1YnNjcmlwdGlvbl9hY3RpdmVfdW50aWwiOiIyMDMwLTAxLTAxVDAwOjAwOjAwWiJ9fQ.test"}})).unwrap();
        let id = platform::hash(&serde_json::to_vec(&["test", "example"]).unwrap());
        assert_eq!(subscription_expiry(&data, &id), Some(1893456000));
        assert_eq!(subscription_expiry(&data, &owner("other")), None);
        assert_eq!(subscription_expiry(b"{}", &id), None);
    }
    #[test]
    fn repeated_refresh_skips_store_and_switch_rechecks_both_without_writing() {
        let (p, store) = fixture();
        let id = owner("one");
        let target = owner("two");
        assert!(auto_save_locked(&p, &id, &store, &inspect).unwrap());
        let counts = || (store.reads.get(), store.writes.get());
        let before = counts();
        for _ in 0..10 {
            assert!(
                !auto_save_locked(&p.clone(), &id, &store, &|_| panic!("already verified"))
                    .unwrap()
            );
        }
        assert_eq!(counts(), before);
        switch_with(&p, &target, Some(&id), &store, &inspect, &validate).unwrap();
        assert_eq!(counts(), (before.0 + 2, before.1));
        assert!(!auto_save_locked(&p, &target, &store, &inspect).unwrap());
        assert_eq!(counts(), (before.0 + 2, before.1));
        platform::atomic(&p.home.join(AUTH), b"two/rotated").unwrap();
        assert!(auto_save_locked(&p, &target, &store, &inspect).unwrap());
        assert_eq!(store.writes.get(), before.1 + 1);
    }
    #[test]
    fn denied_read_never_falls_back_to_overwriting_and_cold_start_rechecks() {
        let (mut p, store) = fixture();
        let id = owner("one");
        assert!(auto_save_locked(&p, &id, &store, &inspect).unwrap());
        p.confirmed_login = Default::default();
        let writes = store.writes.get();
        store.deny_read.set(true);
        assert!(auto_save_locked(&p, &id, &store, &inspect).is_err());
        assert_eq!(store.writes.get(), writes);
        store.deny_read.set(false);
        assert!(!auto_save_locked(&p, &id, &store, &inspect).unwrap());
        assert_eq!(store.writes.get(), writes);
        let old = read(&p).unwrap();
        store.remove(&key(&p, &id).unwrap()).unwrap();
        assert!(switch_with(&p, &owner("two"), Some(&id), &store, &inspect, &validate).is_err());
        assert!(read(&p).unwrap() == old);
        assert_eq!(store.writes.get(), writes);
    }
    #[test]
    fn auto_save_updates_rotated_login_respects_removal_and_reports_errors() {
        let (p, store) = fixture();
        let id = owner("one");
        let save = || auto_save_locked(&p, &id, &store, &inspect);
        assert!(save().unwrap());
        assert!(!save().unwrap());
        platform::atomic(&p.home.join(AUTH), b"one/private-v2").unwrap();
        store.denied.set(true);
        assert!(save().is_err());
        store.denied.set(false);
        assert!(save().unwrap());
        assert_eq!(
            store.get(&key(&p, &id).unwrap()).unwrap().as_slice(),
            b"one/private-v2"
        );
        cards::change(&p, &id, |v| v.manual = true).unwrap();
        remove(&store, &p, &id).unwrap();
        assert!(!save().unwrap());
        switch_with(&p, &owner("two"), Some(&id), &store, &inspect, &validate).unwrap();
        assert!(!index(&p).unwrap().contains_key(&id));
    }
    #[test]
    fn local_deletion_hides_live_card_until_explicit_restore_and_blocks_active_purge() {
        let (p, store) = fixture();
        let id = owner("one");
        let list = inspect(&p).unwrap();
        let before = state::load(&p).unwrap();
        assert!(auto_save_locked(&p, &id, &store, &inspect).unwrap());
        assert!(delete_locked(&p, &id, true, &store, &inspect).is_err());
        assert!(index(&p).unwrap().contains_key(&id));
        delete_locked(&p, &id, false, &store, &inspect).unwrap();
        assert_eq!(state::load(&p).unwrap(), before);
        assert_eq!(identity(&inspect(&p).unwrap()).unwrap(), id);
        assert!(!auto_save_locked(&p, &id, &store, &inspect).unwrap());
        assert!(!index(&p).unwrap().contains_key(&id));
        let catalog = crate::catalog::Catalog::scan(&p);
        assert!(
            !cards::rows(&catalog, Some(&list))
                .iter()
                .any(|r| r.owner == Some(&id))
        );
        cards::change(&p, &id, |v| *v = Default::default()).unwrap();
        assert!(auto_save_locked(&p, &id, &store, &inspect).unwrap());
    }
    #[test]
    fn purge_preserves_other_saved_logins_and_does_not_backup() {
        let (p, store) = fixture();
        let id = owner("personal");
        put(&store, &p, &account("personal"), b"personal/private").unwrap();
        crate::catalog::set_alias_locked(&p, &id, "test").unwrap();
        delete_locked(&p, &id, true, &store, &inspect).unwrap();
        assert!(!state::load(&p).unwrap().roots.contains_key(&id));
        assert!(!index(&p).unwrap().contains_key(&id));
        assert!(store.get(&key(&p, &id).unwrap()).is_err());
        assert!(index(&p).unwrap().contains_key(&owner("two")));
        assert!(cards::preferences(&p).unwrap()[&id].hidden);
        assert!(!cards::read(&p).unwrap().contains_key(&id));
        assert!(!p.vault.join("backups").exists());
    }
    #[test]
    fn failed_desktop_sync_rolls_back_login_without_overwriting_later_changes() {
        for concurrent in [false, true] {
            let (p, store) = fixture();
            let before = state::load(&p).unwrap();
            state::open(&p.db(), true)
                .unwrap()
                .execute_batch("CREATE TRIGGER test AFTER UPDATE ON settings BEGIN SELECT 1; END;")
                .unwrap();
            let check = |profile: &Profile| {
                let list = inspect(profile)?;
                if concurrent && profile.home == p.home && list.desktop_owner == Some(owner("two"))
                {
                    platform::atomic(&p.home.join(AUTH), b"external/new")?;
                }
                Ok(list)
            };
            let error = switch_with(
                &p,
                &owner("two"),
                Some(&owner("one")),
                &store,
                &check,
                &validate,
            )
            .unwrap_err();
            if !concurrent {
                assert!(format!("{error:#}").contains("同步桌面账号失败"));
            }
            assert_eq!(
                identity(&inspect(&p).unwrap()).unwrap(),
                owner(if concurrent { "external" } else { "one" })
            );
            assert_eq!(state::load(&p).unwrap(), before);
        }
    }
    #[test]
    fn switch_refuses_partial_desktop_and_allows_uninitialized_home() {
        let (p, store) = fixture();
        let change = || {
            switch_with(
                &p,
                &owner("two"),
                Some(&owner("one")),
                &store,
                &inspect,
                &validate,
            )
        };
        fs::remove_file(p.db()).unwrap();
        assert!(change().is_err());
        validate(&p, &owner("one")).unwrap();
        fs::remove_file(p.json()).unwrap();
        assert!(!change().unwrap());
        validate(&p, &owner("two")).unwrap();
        assert!(recovery::history(&p).unwrap().is_empty());
    }
    #[test]
    fn round_trip_multiple_accounts_preserves_rotated_login_and_workspace() {
        let (p, store) = fixture();
        let desktop = state::pair(&p.home).unwrap();
        let rotate = |t: &Profile, id: &str| {
            validate(t, id)?;
            platform::atomic(&t.home.join(AUTH), b"two/private-v2")
        };
        switch_with(
            &p,
            &owner("two"),
            Some(&owner("one")),
            &store,
            &inspect,
            &rotate,
        )
        .unwrap();
        assert_eq!(identity(&inspect(&p).unwrap()).unwrap(), owner("two"));
        assert_eq!(index(&p).unwrap().len(), 3);
        assert_eq!(read(&p).unwrap().unwrap().as_slice(), b"two/private-v2");
        platform::atomic(&p.home.join(AUTH), b"two/private-v3").unwrap();
        for (a, b) in [("two", "three"), ("three", "one"), ("one", "two")] {
            switch_with(&p, &owner(b), Some(&owner(a)), &store, &inspect, &validate).unwrap();
            assert_eq!(identity(&inspect(&p).unwrap()).unwrap(), owner(b));
        }
        assert_eq!(read(&p).unwrap().unwrap().as_slice(), b"two/private-v3");
        let (j, d) = state::pair(&p.home).unwrap();
        assert_eq!(j.owner, owner("two"));
        assert_eq!(j, d);
        assert_eq!(j.roots, desktop.0.roots);
        assert_eq!(recovery::history(&p).unwrap().len(), 4);
        let metadata = fs::read_to_string(p.vault.join(INDEX)).unwrap();
        assert!(!metadata.contains("private") && !metadata.contains("example.org"));
        assert_eq!(
            fs::metadata(p.home.join(AUTH))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let catalog = crate::catalog::Catalog::scan(&p);
        let inventory = inspect(&p).unwrap();
        let rows = cards::rows(&catalog, Some(&inventory));
        assert_eq!(rows.iter().filter(|r| r.login.is_some()).count(), 3);
        assert_eq!(
            // The fake in-memory store has no on-disk copies.
            rows.iter()
                .filter(|r| r.kind == cards::Kind::Pending)
                .count(),
            2
        );
    }
    #[test]
    fn expired_missing_wrong_or_locked_login_never_replaces_original() {
        let (p, store) = fixture();
        let old = read(&p).unwrap();
        let from = owner("one");
        let to = owner("two");
        assert!(
            switch_with(&p, &to, Some(&from), &store, &inspect, &|_, _| bail!(
                "expired"
            ))
            .is_err()
        );
        assert!(switch_with(&p, &to, Some(&owner("third")), &store, &inspect, &validate).is_err());
        assert!(
            switch_with(
                &p,
                &owner("unknown"),
                Some(&from),
                &store,
                &inspect,
                &validate
            )
            .is_err()
        );
        store.denied.set(true);
        assert!(switch_with(&p, &to, Some(&from), &store, &inspect, &validate).is_err());
        store.denied.set(false);
        store.set(&key(&p, &to).unwrap(), b"wrong/private").unwrap();
        assert!(switch_with(&p, &to, Some(&from), &store, &inspect, &validate).is_err());
        assert!(read(&p).unwrap() == old);
        remove(&store, &p, &to).unwrap();
        assert!(!index(&p).unwrap().contains_key(&to));
        assert!(store.get(&key(&p, &to).unwrap()).is_err());
        assert!(index(&p).unwrap().contains_key(&owner("three")));
    }
    #[test]
    fn concurrent_login_change_is_not_overwritten() {
        let (p, store) = fixture();
        let concurrent =
            |_: &Profile, _: &str| platform::atomic(&p.home.join(AUTH), b"third-party/new");
        assert!(
            switch_with(
                &p,
                &owner("two"),
                Some(&owner("one")),
                &store,
                &inspect,
                &concurrent
            )
            .is_err()
        );
        assert_eq!(read(&p).unwrap().unwrap().as_slice(), b"third-party/new");
    }
    #[test]
    fn verification_failure_rolls_back_signed_in_and_signed_out_states() {
        for signed_out in [false, true] {
            let (p, store) = fixture();
            if signed_out {
                fs::remove_file(p.home.join(AUTH)).unwrap();
            }
            let old = read(&p).unwrap();
            let from = inspect(&p).unwrap().desktop_owner;
            let fail = |profile: &Profile| {
                let list = inspect(profile)?;
                ensure!(
                    list.desktop_owner != Some(owner("two")),
                    "verification failed"
                );
                Ok(list)
            };
            assert!(
                switch_with(&p, &owner("two"), from.as_deref(), &store, &fail, &validate).is_err()
            );
            assert!(read(&p).unwrap() == old);
        }
    }
    #[test]
    fn private_staging_cleaned_and_incompatible_store_rejected() {
        let path;
        {
            let (_dir, p) = stage().unwrap();
            path = p.home.clone();
            check_file_mode(&p).unwrap();
            platform::atomic(
                &p.home.join("config.toml"),
                b"cli_auth_credentials_store='keyring'",
            )
            .unwrap();
            assert!(check_file_mode(&p).is_err());
            std::os::unix::fs::symlink(p.home.join("config.toml"), p.home.join(AUTH)).unwrap();
            assert!(read(&p).is_err());
        }
        assert!(!path.exists());
    }

    #[test]
    fn export_formats_preserve_native_credentials_and_sub2api_envelope() {
        let native = br#"{"auth_mode":"chatgpt","tokens":{"access_token":"access","refresh_token":"refresh","id_token":"id","account_id":"acct"}}"#;
        assert_eq!(
            export_data(native, &owner("export"), false).unwrap(),
            native
        );
        let encoded = export_data(native, &owner("export"), true).unwrap();
        let value: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(value["type"], "sub2api-data");
        assert_eq!(value["version"], 1);
        assert!(value["exported_at"].as_str().is_some());
        assert_eq!(value["proxies"], serde_json::json!([]));
        let account = &value["accounts"][0];
        assert!(account["name"].as_str().unwrap().starts_with("oauth---"));
        assert_eq!(account["platform"], "openai");
        assert_eq!(account["type"], "oauth");
        assert_eq!(account["credentials"]["access_token"], "access");
        assert_eq!(account["credentials"]["refresh_token"], "refresh");
        assert_eq!(account["credentials"]["id_token"], "id");
        assert_eq!(account["credentials"]["account_id"], "acct");
        assert_eq!(account["concurrency"], 10);
        assert_eq!(account["priority"], 1);
        assert_eq!(account["rate_multiplier"], 1);
        assert_eq!(account["auto_pause_on_expired"], true);
    }

    #[test]
    fn local_store_round_trip_isolated_from_system_credentials() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = FileStore {
            root: dir.path().to_owned(),
        };
        let k = "synthetic";
        store.set(k, b"fixture")?;
        assert!(store.verify_saved(k, b"fixture")?);
        store.set(k, b"rotated fixture")?;
        assert!(!store.verify_saved(k, b"fixture")?);
        assert!(store.verify_saved(k, b"rotated fixture")?);
        store.remove(k)?;
        assert!(store.get_optional(k)?.is_none());
        Ok(())
    }
}
