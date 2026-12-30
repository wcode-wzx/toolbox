//! Trust starts with the public key embedded at build time. Verify the feed
//! before interpreting release metadata, and each artifact before use.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use minisign::{PublicKey, PublicKeyBox, SignatureBox};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

pub const MAX_SIZE: u64 = 256 * 1024 * 1024;
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
pub fn digest(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(64);
    for b in Sha256::digest(data) {
        write!(&mut s, "{b:02x}").unwrap()
    }
    s
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub version: Version,
    pub target: String,
    pub api: u32,
    pub min_host: Version,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub signature: String,
    pub notes: String,
}
impl Artifact {
    pub fn url(&self) -> String {
        let prefix = if self.id == "toolbox" {
            String::new()
        } else {
            format!("{}-", self.id)
        };
        format!(
            "https://github.com/wcode-wzx/toolbox/releases/download/{prefix}v{}/{}",
            self.version, self.name
        )
    }
    pub fn comment(&self) -> String {
        format!(
            "version:{}\tid:{}\ttarget:{}",
            self.version, self.id, self.target
        )
    }
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.id.as_str(),
            "toolbox"
                | "cache"
                | "health"
                | "frameport"
                | "proxygo"
                | "codex"
                | "clipboard"
                | "keyshare"
        ) || self.api != 1
            || self.size == 0
            || self.size > MAX_SIZE
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || self.name.is_empty()
            || self.name.starts_with('.')
            || self.name.len() > 160
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || !self.version.build.is_empty()
            || self.notes.len() > 4096
            || !matches!(
                self.target.as_str(),
                "macos-aarch64"
                    | "macos-x86_64"
                    | "linux-x86_64"
                    | "linux-aarch64"
                    | "windows-x86_64"
                    | "windows-aarch64"
            )
        {
            return Err("更新元数据无效".into());
        }
        Ok(())
    }
    pub fn verify(&self, key: &str, data: &[u8]) -> Result<(), String> {
        self.validate()?;
        if self.target != platform()
            || data.len() as u64 != self.size
            || digest(data) != self.sha256
        {
            return Err("平台、文件大小或 SHA-256 不匹配".into());
        }
        verify(key, &self.signature, data, &self.comment())
    }
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    pub channel: String,
    pub revision: u64,
    pub artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<Artifact>,
}
impl Feed {
    pub fn validate(&self, channel: &str) -> Result<(), String> {
        if !matches!(channel, "stable" | "beta")
            || self.channel != channel
            || self.revision == 0
            || self.artifacts.len() > 32
        {
            return Err("更新通道或版本无效".into());
        }
        let mut ids = std::collections::HashSet::new();
        for a in &self.artifacts {
            a.validate()?;
            if !ids.insert((&a.id, &a.target)) || (channel == "stable" && !a.version.pre.is_empty())
            {
                return Err("更新条目重复或版本不符合通道".into());
            }
        }
        let mut targets = std::collections::HashSet::new();
        for a in &self.previous {
            a.validate()?;
            if a.id != "toolbox"
                || !targets.insert(&a.target)
                || (channel == "stable" && !a.version.pre.is_empty())
                || !self
                    .artifacts
                    .iter()
                    .any(|b| b.id == a.id && b.target == a.target && b.version > a.version)
            {
                return Err("主程序回滚版本无效".into());
            }
        }
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<&Artifact> {
        self.artifacts
            .iter()
            .find(|a| a.id == id && a.target == platform())
    }
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub feed: Feed,
    pub signature: String,
}
impl Signed {
    pub fn check(&self, key: &str, channel: &str) -> Result<(), String> {
        self.feed.validate(channel)?;
        verify(
            key,
            &self.signature,
            &serde_json::to_vec(&self.feed).map_err(|e| e.to_string())?,
            &format!("toolbox-feed-v1:{channel}"),
        )
    }
}
fn decode(s: &str) -> Result<String, String> {
    String::from_utf8(B64.decode(s.trim()).map_err(|_| "签名编码错误")?)
        .map_err(|_| "签名编码无效".into())
}
fn verify(key: &str, signature: &str, data: &[u8], comment: &str) -> Result<(), String> {
    let key =
        PublicKey::from_box(PublicKeyBox::from_string(&decode(key)?).map_err(|_| "无效公钥")?)
            .map_err(|_| "无效公钥")?;
    let sig = SignatureBox::from_string(&decode(signature)?).map_err(|_| "签名格式无效")?;
    minisign::verify(&key, &sig, Cursor::new(data), true, false, false)
        .map_err(|_| "更新签名验证失败")?;
    if sig.trusted_comment().map_err(|_| "无签名说明")? != comment {
        return Err("签名与当前组件或版本不符".into());
    }
    Ok(())
}
pub fn atomic(path: &Path, data: &[u8], exec: bool) -> Result<(), String> {
    let dir = path.parent().ok_or("安装目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(data).map_err(|e| e.to_string())?;
    if exec {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
    }
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn signed_feed() -> (String, Signed, Vec<u8>) {
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        let key = B64.encode(pair.pk.to_box().unwrap().to_bytes());
        let sign = |data: &[u8], comment: &str| {
            B64.encode(
                minisign::sign(None, &pair.sk, data, Some(comment), None)
                    .unwrap()
                    .to_bytes(),
            )
        };
        let data = b"fake worker".to_vec();
        let mut a = Artifact {
            id: "cache".into(),
            version: "1.2.3".parse().unwrap(),
            target: platform(),
            api: 1,
            min_host: "0.1.0".parse().unwrap(),
            name: "cache-test".into(),
            size: data.len() as u64,
            sha256: digest(&data),
            signature: String::new(),
            notes: String::new(),
        };
        a.signature = sign(&data, &a.comment());
        let feed = Feed {
            revision: 2,
            channel: "stable".into(),
            artifacts: vec![a],
            previous: vec![],
        };
        let signature = sign(
            &serde_json::to_vec(&feed).unwrap(),
            "toolbox-feed-v1:stable",
        );
        (key, Signed { feed, signature }, data)
    }
    #[test]
    fn verifies_both_signatures_and_binds_identity() {
        let (key, mut signed, data) = signed_feed();
        signed.check(&key, "stable").unwrap();
        assert!(signed.check(&key, "beta").is_err());
        assert!(signed.check(&signed_feed().0, "stable").is_err());
        let mut a = signed.feed.artifacts[0].clone();
        a.verify(&key, &data).unwrap();
        assert!(a.verify(&key, b"fake workeR").is_err());
        a.id = "health".into();
        assert!(a.verify(&key, &data).is_err());
        signed.feed.revision += 1;
        assert!(signed.check(&key, "stable").is_err());
    }
    #[test]
    fn rejects_unsafe_metadata_before_use() {
        let (_, signed, _) = signed_feed();
        let mut feed = signed.feed;
        let mut a = feed.artifacts[0].clone();
        assert_eq!(
            a.url(),
            "https://github.com/wcode-wzx/toolbox/releases/download/cache-v1.2.3/cache-test"
        );
        a.name = "../file".into();
        assert!(a.validate().is_err());
        feed.artifacts.push(feed.artifacts[0].clone());
        assert!(feed.validate("stable").is_err());
        feed.artifacts.pop();
        feed.artifacts[0].version = "1.2.3-rc.1".parse().unwrap();
        assert!(feed.validate("stable").is_err());
        feed.channel = "beta".into();
        feed.validate("beta").unwrap();
        feed.artifacts[0].api = 2;
        assert!(feed.validate("beta").is_err());
    }
}
