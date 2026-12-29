use crate::{now, Result};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

const DB: &str = "无法访问剪贴板数据库";
const KEY: &str = "钥匙串不可用，已停止记录。请解锁后重试";
const MAX_BYTES: i64 = 200 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub recording: bool,
    pub until: i64,
    pub days: i64,
    pub limit: i64,
    pub excluded: Vec<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            recording: false,
            until: 0,
            days: 7,
            limit: 1000,
            excluded: vec![],
        }
    }
}
impl Settings {
    pub fn valid(&self) -> bool {
        (1..=365).contains(&self.days)
            && (10..=5000).contains(&self.limit)
            && self.excluded.len() <= 100
            && self.excluded.iter().all(|x| {
                !x.is_empty()
                    && x.len() <= 200
                    && x.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            })
    }
}
pub struct History {
    db: Connection,
    pub settings: Settings,
    keys: Option<Keys>,
}
struct Keys {
    cipher: LessSafeKey,
    index: hmac::Key,
}
impl Keys {
    fn new(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != 64 {
            return Err(KEY);
        }
        Ok(Self {
            cipher: LessSafeKey::new(
                UnboundKey::new(&aead::AES_256_GCM, &bytes[..32]).map_err(|_| KEY)?,
            ),
            index: hmac::Key::new(hmac::HMAC_SHA256, &bytes[32..]),
        })
    }
    fn seal(&self, text: &str) -> Result<(Vec<u8>, Vec<u8>)> {
        let hash = hmac::sign(&self.index, text.as_bytes());
        let mut nonce = [0; 12];
        SystemRandom::new().fill(&mut nonce).map_err(|_| KEY)?;
        let mut bytes = text.as_bytes().to_vec();
        self.cipher
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(hash.as_ref()),
                &mut bytes,
            )
            .map_err(|_| KEY)?;
        bytes.extend_from_slice(&nonce);
        Ok((hash.as_ref().to_vec(), bytes))
    }
    fn open(&self, hash: Vec<u8>, mut bytes: Vec<u8>) -> Result<Zeroizing<String>> {
        if !(28..=1_048_604).contains(&bytes.len()) {
            return Err(DB);
        }
        let end = bytes.len() - 12;
        let (body, nonce) = bytes.split_at_mut(end);
        let plain = self
            .cipher
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).map_err(|_| DB)?,
                Aad::from(hash),
                body,
            )
            .map_err(|_| "历史记录无法解密，请检查钥匙串")?;
        let len = plain.len();
        bytes.truncate(len);
        String::from_utf8(bytes).map(Zeroizing::new).map_err(|_| DB)
    }
}

#[cfg(test)]
fn key(_: bool) -> Result<Zeroizing<Vec<u8>>> {
    Ok(Zeroizing::new(vec![17; 64]))
}
#[cfg(all(not(test), target_os = "macos"))]
fn key(create: bool) -> Result<Zeroizing<Vec<u8>>> {
    use security_framework::passwords::*;
    const SERVICE: &str = "app.toolbox.desktop.clipboard";
    const ACCOUNT: &str = "history-v1";
    match get_generic_password(SERVICE, ACCOUNT) {
        Ok(v) => Ok(Zeroizing::new(v)),
        Err(e) if e.code() == -25300 && create => {
            let mut bytes = Zeroizing::new(vec![0; 64]);
            SystemRandom::new().fill(&mut bytes).map_err(|_| KEY)?;
            set_generic_password(SERVICE, ACCOUNT, &bytes).map_err(|_| KEY)?;
            Ok(bytes)
        }
        _ => Err(KEY),
    }
}
#[cfg(all(not(test), not(target_os = "macos")))]
fn key(_: bool) -> Result<Zeroizing<Vec<u8>>> {
    Err(KEY)
}

impl History {
    pub fn init(db: Connection) -> Result<Self> {
        db.execute_batch("PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;
          CREATE TABLE IF NOT EXISTS clips(id INTEGER PRIMARY KEY AUTOINCREMENT, stamp INTEGER NOT NULL, starred INTEGER NOT NULL DEFAULT 0,
          hash BLOB UNIQUE NOT NULL, body BLOB NOT NULL);
          CREATE INDEX IF NOT EXISTS recent ON clips(stamp DESC,id DESC);
          CREATE TABLE IF NOT EXISTS prefs(id INTEGER PRIMARY KEY, data TEXT NOT NULL);").map_err(|_|DB)?;
        let data: Option<String> = db
            .query_row("SELECT max(data) FROM prefs WHERE id=1", [], |r| r.get(0))
            .map_err(|_| DB)?;
        let settings: Settings = data
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(|_| DB)?
            .unwrap_or_default();
        if !settings.valid() {
            return Err(DB);
        }
        let mut h = Self {
            db,
            settings,
            keys: None,
        };
        h.prune()?;
        Ok(h)
    }
    pub fn unlock(&mut self) -> Result<()> {
        if self.keys.is_none() {
            let empty = self
                .db
                .query_row("SELECT NOT EXISTS(SELECT 1 FROM clips)", [], |r| r.get(0))
                .map_err(|_| DB)?;
            let keys = Keys::new(&key(empty)?)?;
            if !empty {
                let (hash, body) = self
                    .db
                    .query_row("SELECT hash,body FROM clips LIMIT 1", [], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .map_err(|_| DB)?;
                keys.open(hash, body)?;
            }
            self.keys = Some(keys);
        }
        Ok(())
    }
    pub fn save(&mut self, next: Settings) -> Result<()> {
        if !next.valid() {
            return Err("请检查保留期限、数量或应用标识");
        }
        self.db
            .execute(
                "INSERT OR REPLACE INTO prefs VALUES(1,?)",
                [serde_json::to_string(&next).map_err(|_| DB)?],
            )
            .map_err(|_| DB)?;
        self.settings = next;
        self.prune()
    }
    pub fn prune(&mut self) -> Result<()> {
        self.db
            .execute(
                "DELETE FROM clips WHERE starred=0 AND stamp < ?",
                [now() - 86400 * self.settings.days],
            )
            .map_err(|_| DB)?;
        // Favourites consume quota but are never evicted.
        self.db.execute("DELETE FROM clips WHERE id IN (
            SELECT id FROM (SELECT id,starred,row_number() OVER w AS n,sum(length(body)) OVER w AS bytes
            FROM clips WINDOW w AS (ORDER BY starred DESC,stamp DESC,id DESC)) WHERE starred=0 AND (n>? OR bytes>?))",
            params![self.settings.limit,MAX_BYTES]).map_err(|_|DB)?;
        Ok(())
    }
    pub fn add(&mut self, text: &str) -> Result<()> {
        if text.len() > 1048576 || text.trim().is_empty() || crate::sensitive(text) {
            return Ok(());
        }
        let (hash, body) = self.keys.as_ref().ok_or(KEY)?.seal(text)?;
        let tx = self.db.transaction().map_err(|_| DB)?;
        // Use a fresh monotonic id even for two copies in the same second.
        tx.execute("INSERT OR REPLACE INTO clips(stamp,starred,hash,body) VALUES(?1,coalesce((SELECT starred FROM clips WHERE hash=?2),0),?2,?3)",params![now(),hash,body]).map_err(|_|DB)?;
        tx.commit().map_err(|_| DB)?;
        self.prune()
    }
    pub fn text(&mut self, id: i64) -> Result<Zeroizing<String>> {
        self.unlock()?;
        let (hash, body) = self
            .db
            .query_row("SELECT hash,body FROM clips WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(|_| "记录已失效")?;
        self.keys.as_ref().ok_or(KEY)?.open(hash, body)
    }
    pub fn list(&mut self, filter: &str, q: &str, offset: usize) -> Result<Value> {
        if q.len() > 1024
            || offset > 5000
            || !matches!(filter, "all" | "starred" | "links" | "text")
        {
            return Err("查询条件无效");
        }
        let q = q.to_lowercase();
        let mut items = vec![];
        if self
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM clips)", [], |r| {
                r.get::<_, bool>(0)
            })
            .map_err(|_| DB)?
        {
            self.unlock()?;
        }
        // Most browsing needs no content filter. Skip older pages inside SQLite.
        let direct = q.is_empty() && matches!(filter, "all" | "starred");
        let mut stmt=self.db.prepare("SELECT id,stamp,starred,hash,body FROM clips WHERE ?=0 OR starred=1 ORDER BY stamp DESC,id DESC LIMIT ? OFFSET ?").map_err(|_|DB)?;
        let mut rows = stmt
            .query(params![
                filter == "starred",
                if direct { 41 } else { -1 },
                if direct { offset } else { 0 }
            ])
            .map_err(|_| DB)?;
        let mut skip = if direct { 0 } else { offset };
        let mut more = false;
        while let Some(row) = rows.next().map_err(|_| DB)? {
            let text = self
                .keys
                .as_ref()
                .ok_or(KEY)?
                .open(row.get(3).map_err(|_| DB)?, row.get(4).map_err(|_| DB)?)?;
            let link = ["http://", "https://"]
                .iter()
                .any(|s| text.trim_start().starts_with(s))
                && text.split_whitespace().count() == 1;
            if filter == "links" && !link
                || filter == "text" && link
                || !q.is_empty() && !Zeroizing::new(text.to_lowercase()).contains(&q)
            {
                continue;
            }
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if items.len() == 40 {
                more = true;
                break;
            }
            items.push(json!({"id":row.get::<_,i64>(0).map_err(|_|DB)?,"stamp":row.get::<_,i64>(1).map_err(|_|DB)?,
                "starred":row.get::<_,bool>(2).map_err(|_|DB)?,"link":link,"preview":text.chars().take(180).collect::<String>()}));
        }
        Ok(json!({"items":items,"more":more}))
    }
    pub fn stats(&self) -> Result<Value> {
        self.db.query_row("SELECT count(*),coalesce(sum(starred),0),coalesce(sum(length(body)),0),
            count(CASE WHEN stamp>=unixepoch('now','localtime','start of day','utc') THEN 1 END) FROM clips",[],|r|{
                Ok(json!({"count":r.get::<_,i64>(0)?,"favorites":r.get::<_,i64>(1)?,"bytes":r.get::<_,i64>(2)?,"today":r.get::<_,i64>(3)?}))
            }).map_err(|_|DB)
    }
    pub fn star(&self, id: i64) -> Result<()> {
        if self
            .db
            .execute("UPDATE clips SET starred=1-starred WHERE id=?", [id])
            .map_err(|_| DB)?
            == 0
        {
            return Err("记录已失效");
        }
        Ok(())
    }
    pub fn delete(&mut self, ids: Vec<i64>) -> Result<()> {
        if ids.is_empty() || ids.len() > 5000 {
            return Err("请选择记录");
        }
        let tx = self.db.transaction().map_err(|_| DB)?;
        for id in ids {
            tx.execute("DELETE FROM clips WHERE id=?", [id])
                .map_err(|_| DB)?;
        }
        tx.commit().map_err(|_| DB)
    }
    pub fn clear(&self) -> Result<()> {
        self.db
            .execute("DELETE FROM clips WHERE starred=0", [])
            .map_err(|_| DB)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> History {
        let mut h = History::init(Connection::open_in_memory().unwrap()).unwrap();
        h.keys = Some(Keys::new(&[7; 64]).unwrap());
        h
    }
    #[test]
    fn ciphertext_is_authenticated_and_plaintext_absent() {
        let text = "private note 仅限本机";
        let mut h = fixture();
        h.add(text).unwrap();
        let bytes: Vec<u8> =
            h.db.query_row("SELECT body FROM clips", [], |r| r.get(0))
                .unwrap();
        assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()));
        assert_eq!(h.text(1).unwrap().as_str(), text);
        h.keys = Some(Keys::new(&[8; 64]).unwrap());
        assert!(h.text(1).is_err());
        h.keys = Some(Keys::new(&[7; 64]).unwrap());
        h.db.execute("UPDATE clips SET hash=zeroblob(32)", [])
            .unwrap();
        assert!(h.text(1).is_err());
    }
    #[test]
    fn duplicate_preserves_favorite_and_order() {
        let mut h = fixture();
        h.add("消息 AbC").unwrap();
        h.star(1).unwrap();
        h.add("https://example.org/").unwrap();
        h.add("消息 AbC").unwrap();
        assert_eq!(h.stats().unwrap()["count"], 2);
        assert_eq!(h.list("all", "", 0).unwrap()["items"][0]["id"], 3);
        assert_eq!(
            h.list("starred", "abc", 0).unwrap()["items"][0]["preview"],
            "消息 AbC"
        );
        assert_eq!(h.list("links", "", 0).unwrap()["items"][0]["id"], 2);
        assert!(h.star(1).is_err());
        h.clear().unwrap();
        assert_eq!(h.stats().unwrap()["count"], 1);
        h.delete(vec![3]).unwrap();
        assert_eq!(h.stats().unwrap()["count"], 0);
    }
    #[test]
    fn limits_expiry_pagination_and_previews() {
        let mut h = fixture();
        h.add("a long note ".repeat(500).as_str()).unwrap();
        h.star(1).unwrap();
        for i in 0..41 {
            h.add(&format!("row {i}")).unwrap()
        }
        assert_eq!(
            h.list("starred", "", 0).unwrap()["items"][0]["preview"]
                .as_str()
                .unwrap()
                .len(),
            180
        );
        assert_eq!(h.list("text", "row", 0).unwrap()["more"], true);
        assert_eq!(
            h.list("text", "row", 40).unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let mut p = h.settings.clone();
        p.limit = 10;
        h.save(p).unwrap();
        assert_eq!(h.stats().unwrap()["count"], 10);
        h.db.execute("UPDATE clips SET stamp=0", []).unwrap();
        h.prune().unwrap();
        assert_eq!(h.stats().unwrap()["count"], 1);
        assert!(h.list("unknown", "", 0).is_err());
    }
    #[test]
    fn secrets_and_oversized_input_are_discarded() {
        let mut h = fixture();
        for s in [
            "  ",
            "123456",
            "验证码 1234",
            "token=hidden",
            "api_key: topsecret",
            "sk-abcdefghij",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "ghp_dummytoken123",
            "https://user:password@example.com/",
            "Authorization: Bearer test",
        ] {
            h.add(s).unwrap()
        }
        h.add(&"x".repeat(1048577)).unwrap();
        assert_eq!(h.stats().unwrap()["count"], 0);
    }
}
