//! Packages are immutable ZIPs addressed by digest. Only installed.json selects the active version.
use super::{sandbox, Asset, Listing, Manifest, Registry, Runtime, Version, API};
use plugin_api::PluginManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

pub const MAX_PACKAGE: usize = 4 * 1024 * 1024;
const MAX_STATE: usize = 4 * 1024 * 1024;
const MAX_MODULE: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone)]
pub struct Record {
    pub current: Manifest,
    previous: Option<Manifest>,
    pub enabled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    id: String,
    version: Version,
    api_version: u32,
}

pub struct Library {
    root: PathBuf,
    records: BTreeMap<String, Record>,
    host: Version,
}

fn atomic_write(path: &Path, data: &[u8]) -> Result<(), String> {
    let root = path.parent().ok_or("插件目录无效")?;
    fs::create_dir_all(root).map_err(|_| "无法创建插件目录")?;
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| "无法创建临时文件")?;
    file.write_all(data)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| "无法保存插件")?;
    file.persist(path).map_err(|_| "无法切换插件版本")?;
    Ok(())
}

fn bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "插件文件读取失败")?;
    if data.len() > limit {
        return Err("插件文件过大".into());
    }
    Ok(data)
}

pub(crate) fn digest(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for b in Sha256::digest(data) {
        write!(&mut hash, "{b:02x}").unwrap();
    }
    hash
}

fn module(p: &Manifest, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let asset = p.target_asset().ok_or("没有当前平台的发布包")?;
    if bytes.len() > MAX_PACKAGE
        || bytes.len() as u64 != asset.size
        || !digest(bytes).eq_ignore_ascii_case(&asset.sha256)
    {
        return Err("安装包大小或 SHA-256 不匹配".into());
    }
    // Never extract filesystem paths supplied by the archive.
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "安装包不是有效 ZIP")?;
    if archive.len() != 2 {
        return Err("安装包仅允许 plugin.json 与 main.wasm".into());
    }
    let mut wasm = None;
    let mut identity = None;
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|_| "无法打开安装包成员")?;
        if !file.is_file() || file.is_symlink() {
            return Err("安装包不能包含链接或目录".into());
        }
        match file.name() {
            "plugin.json" => {
                identity = Some(
                    serde_json::from_slice::<Identity>(&bounded(file, 4096)?)
                        .map_err(|_| "插件身份文件无效")?,
                )
            }
            "main.wasm" => wasm = Some(bounded(file, MAX_MODULE)?),
            _ => return Err("安装包包含未声明的文件".into()),
        }
    }
    let id = identity.ok_or("缺少 plugin.json")?;
    if id.id != p.id || id.version != p.version || id.api_version != API {
        return Err("安装包身份与索引不一致".into());
    }
    wasm.ok_or_else(|| "缺少 main.wasm".into())
}

impl Library {
    pub fn load(root: PathBuf, host: &str) -> Result<Self, String> {
        let host = Version::parse(host).map_err(|_| "宿主版本无效")?;
        let records: BTreeMap<String, Record> = match File::open(root.join("installed.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(_) => return Err("无法读取本地安装记录".into()),
            Ok(file) => serde_json::from_slice(&bounded(file, MAX_STATE)?)
                .map_err(|_| "安装记录损坏，已停止外部插件加载")?,
        };
        for (id, r) in &records {
            for p in std::iter::once(&r.current).chain(&r.previous) {
                if &p.id != id
                    || !p.valid()
                    || p.runtime != Runtime::Web
                    || p.repository != r.current.repository
                {
                    return Err("本地插件清单无效".into());
                }
            }
        }
        Ok(Self {
            root,
            records,
            host,
        })
    }

    pub fn installed(&self) -> impl Iterator<Item = &Record> {
        self.records.values()
    }
    pub fn record(&self, id: &str) -> Option<&Record> {
        self.records.get(id)
    }
    pub fn listings(&self, mut index: Registry, builtins: &[PluginManifest]) -> Vec<Listing> {
        // An unavailable index must not make uninstall or rollback inaccessible.
        let indexed = index.plugins.len();
        for record in self.installed() {
            if !index.plugins.iter().any(|p| p.id == record.current.id) {
                index.plugins.push(record.current.clone());
            }
        }
        index
            .plugins
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut row = p.listing(builtins, &self.host);
                row.offline_only = i >= indexed;
                if !row.offline_only
                    && row.manifest.runtime == Runtime::Web
                    && row.incompatibility.is_none()
                {
                    row.package_hash = row.manifest.target_asset().map(|a| a.sha256.clone());
                }
                if let Some(record) = self.record(&row.manifest.id) {
                    row.installed_version = Some(record.current.version.to_string());
                    row.previous_version = record.previous.as_ref().map(|p| p.version.to_string());
                    row.update = row.manifest.version > record.current.version;
                    row.added_permissions = row.manifest.capabilities.clone();
                    if record.current.repository != row.manifest.repository {
                        row.incompatibility = Some("仓库地址已改变，无法直接更新".into());
                        row.package_hash = None;
                    }
                }
                row
            })
            .collect()
    }
    fn package_path(&self, asset: &Asset) -> PathBuf {
        self.root
            .join(format!("{}.zip", asset.sha256.to_ascii_lowercase()))
    }
    fn check(&self, p: &Manifest) -> Result<(), String> {
        if !p.valid() || p.runtime != Runtime::Web {
            return Err("仅支持索引中的 Web 插件".into());
        }
        if let Some(reason) = p.incompatibility(&self.host) {
            return Err(reason);
        }
        Ok(())
    }
    fn read_module(&self, p: &Manifest) -> Result<Vec<u8>, String> {
        self.check(p)?;
        let path = self.package_path(p.target_asset().ok_or("平台不匹配")?);
        let bytes = bounded(
            File::open(path).map_err(|_| "未找到已安装的插件包")?,
            MAX_PACKAGE,
        )?;
        module(p, &bytes)
    }
    pub fn run(&self, id: &str, version: &str, input: &str) -> Result<String, String> {
        let record = self.record(id).ok_or("插件未安装")?;
        if !record.enabled {
            return Err("插件已停用".into());
        }
        if record.current.version.to_string() != version {
            return Err("版本已变化，请重新打开插件".into());
        }
        sandbox::execute(&self.read_module(&record.current)?, Some(input))
    }
    // Persist the entire selection before deleting any old archive.
    fn commit(&mut self, id: &str, next: Option<Record>) -> Result<(), String> {
        let mut records = self.records.clone();
        let old = records.remove(id);
        if let Some(record) = next {
            records.insert(id.to_owned(), record);
        }
        let bytes = serde_json::to_vec(&records).map_err(|_| "安装记录序列化失败")?;
        if bytes.len() > MAX_STATE {
            return Err("本地安装记录超出上限".into());
        }
        atomic_write(&self.root.join("installed.json"), &bytes)?;
        self.records = records;
        if let Some(record) = old {
            for p in std::iter::once(record.current).chain(record.previous) {
                self.remove_unused(&p)
            }
        }
        Ok(())
    }
    fn remove_unused(&self, p: &Manifest) {
        if let Some(asset) = p.target_asset() {
            let used = self
                .installed()
                .flat_map(|r| std::iter::once(&r.current).chain(&r.previous))
                .filter_map(Manifest::target_asset)
                .any(|a| a.sha256.eq_ignore_ascii_case(&asset.sha256));
            if !used {
                let _ = fs::remove_file(self.package_path(asset));
            }
        }
    }
    pub fn install(
        &mut self,
        p: &Manifest,
        expected_hash: &str,
        fetch: impl FnOnce(&Asset) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        self.check(p)?;
        let asset = p.target_asset().ok_or("缺少适配的安装包")?;
        if asset.sha256 != expected_hash {
            return Err("索引已变化，请重新确认安装包".into());
        }
        let old = self.record(&p.id);
        if old
            .is_some_and(|r| r.current.version >= p.version || r.current.repository != p.repository)
        {
            return Err("仅允许从同一仓库更新到更高版本".into());
        }
        let next = Record {
            current: p.clone(),
            previous: old.map(|r| r.current.clone()),
            enabled: old.is_none_or(|r| r.enabled),
        };
        let bytes = fetch(asset)?;
        sandbox::execute(&module(p, &bytes)?, None)?;
        atomic_write(&self.package_path(asset), &bytes)?;
        let result = self.commit(&p.id, Some(next));
        if result.is_err() {
            self.remove_unused(p)
        }
        result
    }
    pub fn rollback(&mut self, id: &str) -> Result<(), String> {
        let record = self.record(id).ok_or("插件未安装")?;
        let p = record.previous.as_ref().ok_or("没有可回滚的版本")?;
        sandbox::execute(&self.read_module(p)?, None)?;
        self.commit(
            id,
            Some(Record {
                current: p.clone(),
                previous: None,
                enabled: record.enabled,
            }),
        )
    }
    pub fn configure(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let mut next = self.record(id).ok_or("插件未安装")?.clone();
        if enabled {
            self.check(&next.current)?
        }
        next.enabled = enabled;
        self.commit(id, Some(next))
    }
    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        self.record(id).ok_or("插件未安装")?;
        self.commit(id, None)
    }
}
