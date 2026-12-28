//! Local user notes. They never participate in Codex authentication or exports.
use super::{FileStore, Store};
use crate::platform::{self, Profile};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const FILE: &str = "original-account-index.json";
pub type Fields = Zeroizing<[String; 4]>;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    id: String,
    revision: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_key: Option<String>,
}

pub enum Request {
    List,
    Open(Entry),
    Save(Option<Entry>, Fields),
    Delete(Entry),
}

#[derive(Debug)]
pub struct InvalidRecord;
impl std::fmt::Display for InvalidRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("资料格式异常。")
    }
}
impl std::error::Error for InvalidRecord {}

pub enum Reply {
    List(Vec<Entry>),
    Open(Entry, Fields),
}

fn url_text(input: &str) -> String {
    let text = input.trim();
    match text.strip_prefix(r"https\://") {
        Some(rest) => format!("https://{rest}"),
        None => text.to_owned(),
    }
}

pub fn parse(input: &str) -> Result<Fields> {
    ensure!(input.len() <= 8256, "单条记录过长。");
    let mut pieces = input.trim().split("----");
    let [account, password, second, mail] =
        std::array::from_fn(|_| pieces.next().unwrap_or_default());
    ensure!(
        pieces.next().is_none(),
        "只支持单条记录。字段含有分隔符时请分栏填写。"
    );
    let fields = Zeroizing::new([
        account.trim().into(),
        password.into(),
        url_text(second),
        url_text(mail),
    ]);
    validate(&fields)?;
    Ok(fields)
}

fn validate(fields: &Fields) -> Result<()> {
    let [account, _, second, mail] = &**fields;
    ensure!(
        fields.iter().all(|s| !s.trim().is_empty()),
        "请填写账号、密码、2FA 和邮件 URL 四个字段。"
    );
    ensure!(
        fields.iter().all(|s| !s.chars().any(char::is_control)),
        "请只录入一条记录，不要包含换行或控制字符。"
    );
    ensure!(
        account.len() <= 320 && !account.chars().any(char::is_whitespace),
        "请检查账号格式。"
    );
    ensure!(
        fields.iter().map(String::len).sum::<usize>() <= 8192,
        "单条记录不能超过 8 KiB。"
    );
    let https = |s: &str| {
        s.starts_with("https://")
            && !s.chars().any(char::is_whitespace)
            && url::Url::parse(s)
                .is_ok_and(|u| u.has_host() && u.username().is_empty() && u.password().is_none())
    };
    ensure!(https(mail), "邮件 URL 需要完整的 HTTPS 地址。");
    if second.contains("://") {
        ensure!(
            https(second) || second.starts_with("otpauth://"),
            "2FA 可填写密钥、HTTPS 地址或 otpauth 地址。"
        );
    }
    Ok(())
}

fn masked(account: &str) -> String {
    let name = account.split('@').next().unwrap_or_default();
    let first = name.chars().next().unwrap_or('*');
    let last = if name.chars().count() > 3 {
        name.chars().last().unwrap_or('*')
    } else {
        '*'
    };
    let suffix = if account.contains('@') { "@***" } else { "" };
    format!("{first}***{last}{suffix}")
}

fn index(p: &Profile) -> Result<Vec<Entry>> {
    let path = p.vault.join(FILE);
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let entries: Vec<Entry> =
        platform::read(&path).map_err(|_| anyhow::anyhow!("原始账号索引损坏，未修改任何记录。"))?;
    let mut ids = std::collections::BTreeSet::new();
    ensure!(
        entries.iter().all(|e| e.id.len() == 64
            && e.id.bytes().all(|v| v.is_ascii_hexdigit())
            && ids.insert(&e.id)),
        "原始账号索引异常。"
    );
    Ok(entries)
}

fn item(p: &Profile, id: &str) -> String {
    format!(
        "original.v1.{}.{}",
        platform::hash(p.vault.as_os_str().as_encoded_bytes()),
        id
    )
}

pub fn run(p: &Profile, request: Request) -> Result<Reply> {
    ensure!(!p.demo(), "示例模式不保存真实原始账号。");
    if matches!(request, Request::List) {
        // The index is replaced atomically. Listing never creates a record directory.
        return Ok(Reply::List(index(p)?));
    }
    execute(p, request, &FileStore::new(p)?)
}

pub(super) fn execute(p: &Profile, request: Request, store: &impl Store) -> Result<Reply> {
    let _lock = p.lock()?;
    let mut entries = index(p)?;
    let current = |entry: &Entry| {
        entries
            .iter()
            .position(|e| e == entry)
            .context("记录已在其他窗口变更，请重新打开列表。")
    };
    let path = p.vault.join(FILE);
    match request {
        Request::List => {}
        Request::Open(mut entry) => {
            let i = current(&entry)?;
            let bytes = store.get(&item(p, &entry.id))?;
            let fields: Fields =
                Zeroizing::new(serde_json::from_slice(&bytes).map_err(|_| InvalidRecord)?);
            validate(&fields).map_err(|_| InvalidRecord)?;
            // Migrate on explicit open, without scanning other saved-login files.
            let email_key = crate::cards::email_key(p, &fields[0]);
            if entry.email_key != email_key {
                entries[i].email_key = email_key;
                platform::save(&path, &entries)?;
                entry = entries[i].clone();
            }
            return Ok(Reply::Open(entry, fields));
        }
        Request::Save(previous, fields) => {
            validate(&fields)?;
            let pos = previous.as_ref().map(current).transpose()?;
            let revision = platform::new_id();
            let id = previous
                .as_ref()
                .map(|e| e.id.clone())
                .unwrap_or_else(|| platform::hash(revision.as_bytes()));
            let key = item(p, &id);
            let entry = Entry {
                id,
                revision,
                label: masked(&fields[0]),
                email_key: crate::cards::email_key(p, &fields[0]),
            };
            let bytes = Zeroizing::new(serde_json::to_vec(&*fields)?);
            if let Some(i) = pos {
                entries[i] = entry;
            } else {
                ensure!(!entries.iter().any(|v| v.id == entry.id), "请重试保存。");
                entries.insert(0, entry);
            }
            store.set(&key, &bytes)?;
            if let Err(e) = platform::save(&path, &entries) {
                if pos.is_none() && !index(p)?.iter().any(|v| v.id == entries[0].id) {
                    store
                        .remove(&key)
                        .context("索引写入失败，本机保存文件未能清理。")?;
                }
                return Err(e).context("本机保存文件已处理，索引写入失败，请重新打开核对。");
            }
        }
        Request::Delete(entry) => {
            let i = current(&entry)?;
            store.remove(&item(p, &entry.id))?;
            entries.remove(i);
            platform::save(&path, &entries).context("本机保存文件已删除，索引清理失败。")?;
        }
    }
    Ok(Reply::List(entries))
}
