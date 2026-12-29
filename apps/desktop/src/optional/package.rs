//! Signed optional releases live outside the v1 feed so older clients can
//! continue validating their original, closed set of components.
use super::*;
use std::io::{Cursor, Read};
use toolbox_updater::{Artifact, Signed};
pub const MAX: u64 = 32 * 1024 * 1024;
pub const ID: &str = "clipboard";

pub fn artifact<'a>(signed: &'a Signed, key: &str) -> Result<&'a Artifact, String> {
    signed.check(key, "stable")?;
    let a = signed.feed.get(ID).ok_or("没有适合本机的可选插件包")?;
    if !cfg!(target_os = "macos")
        || a.name != format!("{ID}-{}-{}.zip", a.version, a.target)
        || a.size > MAX
        || a.min_host < semver::Version::new(1, 1, 0)
    {
        return Err("可选插件平台或包信息无效".into());
    }
    Ok(a)
}
pub fn read_signed(path: &Path, key: &str) -> Result<Signed, String> {
    if fs::metadata(path).map_err(|_| "未找到可选插件索引")?.len() > plugin_store::LIMIT as u64
    {
        return Err("索引过大".into());
    }
    parse(&fs::read(path).map_err(|_| "索引不可读")?, key)
}
fn parse(data: &[u8], key: &str) -> Result<Signed, String> {
    let signed = serde_json::from_slice(data).map_err(|_| "可选插件索引格式无效")?;
    artifact(&signed, key)?;
    Ok(signed)
}
pub struct Contents {
    pub worker: Vec<u8>,
    pub ui: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    id: String,
    version: String,
    api_version: u32,
    min_host_version: String,
    capabilities: Vec<String>,
}

pub fn unpack(a: &Artifact, key: &str, data: &[u8]) -> Result<Contents, String> {
    a.verify(key, data)?;
    if a.min_host > crate::updates::host_version() {
        return Err(format!("需要 Toolbox {}", a.min_host));
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| "无法读取原生安装包")?;
    if zip.len() != 4 {
        return Err("安装包文件数量错误".into());
    }
    // Read only named files into memory. Never extract archive paths to disk.
    let mut read = |name: &str, limit: u64| -> Result<Vec<u8>, String> {
        let f = zip.by_name(name).map_err(|_| "缺少必要文件")?;
        if !f.is_file() || f.is_symlink() || f.size() == 0 || f.size() > limit {
            return Err("无效的安装包文件".into());
        }
        let size = f.size();
        let mut bytes = vec![];
        f.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "解压失败")?;
        if bytes.len() as u64 != size {
            return Err("文件大小不匹配".into());
        }
        Ok(bytes)
    };
    let p: Identity =
        serde_json::from_slice(&read("plugin.json", 4096)?).map_err(|_| "插件身份无效")?;
    if p.id != ID
        || p.version != a.version.to_string()
        || p.min_host_version != a.min_host.to_string()
        || p.api_version != 1
        || p.capabilities != native_runtime::clipboard("").capabilities
    {
        return Err("插件身份、版本或授权能力不匹配".into());
    }
    let worker = read("plugin-clipboard", MAX)?;
    let js = String::from_utf8(read("ui/main.js", 2 * 1024 * 1024)?).map_err(|_| "界面脚本无效")?;
    let css = String::from_utf8(read("ui/style.css", 512 * 1024)?).map_err(|_| "界面样式无效")?;
    if js.to_ascii_lowercase().contains("</script") || css.to_ascii_lowercase().contains("</style")
    {
        return Err("界面包含不支持的标签".into());
    }
    let ui=format!(r#"<!DOCTYPE html><html lang="zh-CN"><meta charset="utf-8"><style>{css}</style><body><div id="app"></div><script>{js}</script></body></html>"#).into_bytes();
    Ok(Contents { worker, ui })
}
impl Addon {
    pub fn catalog(&self, mode: Mode) -> Result<Option<Signed>, String> {
        let _guard = self.index.lock().unwrap();
        let file = self.root.join("stable.json");
        let mut cached = read_signed(&file, &self.key).ok();
        let mut accept = |bytes: Vec<u8>| -> Result<(), String> {
            let new = parse(&bytes, &self.key)?;
            if let Some(old) = &cached {
                if new.signature == old.signature {
                    return Ok(());
                }
                if new.feed.revision < old.feed.revision
                    || new.feed.get(ID).unwrap().version < old.feed.get(ID).unwrap().version
                    || new.feed.revision == old.feed.revision
                {
                    return Err("可选插件索引版本已过期".into());
                }
            }
            atomic(&file, &bytes, false)?;
            cached = Some(new);
            Ok(())
        };
        let local = self.inbox.join("stable.json");
        if self.fixture.is_some() && local.is_file() {
            if let Ok(s) = read_signed(&local, &self.key) {
                let _ = accept(serde_json::to_vec(&s).unwrap());
            }
        }
        if mode != Mode::Local && self.fixture.is_none() && cfg!(target_os = "macos") {
            let mut cmd = if mode == Mode::Private {
                let mut cmd = marketplace::gh();
                cmd.args([
                    "api",
                    "-H",
                    "Accept: application/vnd.github.raw+json",
                    "repos/wcode-wzx/toolbox/contents/registry/optional/stable.json?ref=main",
                ]);
                cmd
            } else {
                let mut cmd = marketplace::curl(plugin_store::LIMIT, 12);
                cmd.arg("https://raw.githubusercontent.com/wcode-wzx/toolbox/main/registry/optional/stable.json");
                cmd
            };
            cmd.env_remove("TOOLBOX_SIGNING_KEY_PATH");
            let data = marketplace::download(
                cmd,
                plugin_store::LIMIT,
                15,
                "可选插件索引暂不可用，保留已验证的本地版本",
            )?;
            accept(data)?;
        }
        Ok(cached)
    }
    pub fn listing(&self, remote: Option<Signed>) -> Option<Value> {
        let state = self.state.lock().unwrap();
        let r = state.record.as_ref();
        let current = r.and_then(|r| r.current.feed.get(ID));
        let a = remote.as_ref().and_then(|s| s.feed.get(ID)).or(current)?;
        Some(listing(a, r, remote.is_none()))
    }
    pub fn archive(&self, a: &Artifact) -> PathBuf {
        self.root.join(format!("{}.zip", a.sha256))
    }
    pub fn fetch(&self, a: &Artifact, private: bool) -> Result<Vec<u8>, String> {
        let path = self.inbox.join(&a.name);
        let data = if path.metadata().is_ok_and(|m| m.len() == a.size) {
            fs::read(path).map_err(|_| "无法读取离线包")?
        } else if self.fixture.is_some() {
            return Err("缺少测试包".into());
        } else {
            marketplace::fetch_asset(
                plugin_store::REPOSITORY,
                &format!("{ID}-v{}", a.version),
                &plugin_store::Asset {
                    platform: plugin_api::Platform::Macos,
                    arch: std::env::consts::ARCH.into(),
                    name: a.name.clone(),
                    size: a.size,
                    sha256: a.sha256.clone(),
                },
                private,
            )?
        };
        a.verify(&self.key, &data)?;
        Ok(data)
    }
}
fn listing(a: &Artifact, r: Option<&Record>, offline: bool) -> Value {
    let p = native_runtime::clipboard("");
    let current = r.and_then(|r| r.current.feed.get(ID));
    let previous = r.and_then(|r| r.previous.as_ref()?.feed.get(ID));
    let problem = (a.min_host > crate::updates::host_version())
        .then(|| format!("需要 Toolbox {}", a.min_host));
    json!({"id":ID,"name":p.name,"description":p.description,"category":"效率工具","official":true,
        "repository":plugin_store::REPOSITORY,"runtime":"native","optional":true,"version":a.version,
        "minHostVersion":a.min_host,"apiVersion":1,"background":true,"platforms":p.platforms,
        "widgets":[{"id":"summary","name":"剪贴板概览"}],"capabilities":p.capabilities,
        "permissions":p.capabilities.iter().map(|c|plugin_api::permissions::description(c)).collect::<Vec<_>>(),
        "addedPermissions":[],"incompatibility":problem,"offlineOnly":offline,
        "release":{"tag":format!("{ID}-v{}",a.version),"assets":[{"platform":"macos","arch":std::env::consts::ARCH,
            "name":a.name,"size":a.size,"sha256":a.sha256}]},
        "packageHash":(!offline).then_some(&a.sha256),"installedVersion":current.map(|a|&a.version),
        "previousVersion":previous.map(|a|&a.version),"update":current.is_some_and(|c|a.version>c.version)})
}

impl Addon {
    pub fn import(&self, path: &Path) -> Result<(), String> {
        let s = read_signed(path, &self.key)?;
        let a = artifact(&s, &self.key)?;
        let archive = path.with_file_name(&a.name);
        if !archive
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == a.size)
        {
            return Err(format!("请选择与 {} 放在一起的签名清单", a.name));
        }
        let data = fs::read(archive).map_err(|_| "无法读取离线包")?;
        unpack(a, &self.key, &data)?;
        let _guard = self.index.lock().unwrap();
        let file = self.root.join("stable.json");
        if let Ok(old) = read_signed(&file, &self.key) {
            if old.signature != s.signature
                && (old.feed.revision >= s.feed.revision
                    || old.feed.get(ID).unwrap().version >= a.version)
            {
                return Err("请使用更新的签名清单与安装包".into());
            }
        }
        atomic(&self.inbox.join(&a.name), &data, false)?;
        atomic(
            &file,
            &serde_json::to_vec(&s).map_err(|_| "无效的插件清单")?,
            false,
        )
    }
}
