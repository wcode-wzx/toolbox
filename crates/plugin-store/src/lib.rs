//! Data-only registry. Parsing an index cannot register a plugin or grant permissions.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixtures;
pub mod packages;
mod sandbox;
use plugin_api::{permissions, Platform, PluginManifest};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const REPOSITORY: &str = "wcode-wzx/toolbox";
pub const BUNDLED: &[u8] = include_bytes!("../../../registry/registry.json");
pub const LIMIT: usize = 1024 * 1024;
pub const SCHEMA: u32 = 1;
pub const API: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Registry {
    pub schema_version: u32,
    pub plugins: Vec<Manifest>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub description: String,
    pub category: String,
    pub repository: String,
    pub official: bool,
    pub runtime: Runtime,
    pub api_version: u32,
    pub min_host_version: Version,
    pub platforms: Vec<Platform>,
    pub capabilities: Vec<String>,
    pub background: bool,
    pub widgets: Vec<Widget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    Builtin,
    Web,
    Native,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub tag: String,
    pub assets: Vec<Asset>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub platform: Platform,
    pub arch: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

fn identifier(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn label(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
}
fn unique<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(i, x)| !items[..i].contains(x))
}
pub fn repository_valid(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, name)| {
        !owner.is_empty()
            && owner.len() <= 39
            && owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !matches!(name, "" | "." | "..")
            && name.len() <= 100
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    })
}

impl Manifest {
    fn valid(&self) -> bool {
        let id_ok = if self.official {
            self.repository == REPOSITORY && identifier(&self.id) && self.id != "host"
        } else {
            self.runtime != Runtime::Builtin
                && !self.repository.eq_ignore_ascii_case(REPOSITORY)
                && self.id.split_once('.').is_some_and(|(owner, slug)| {
                    identifier(owner)
                        && identifier(slug)
                        && self
                            .repository
                            .split('/')
                            .next()
                            .is_some_and(|o| o.eq_ignore_ascii_case(owner))
                })
        };
        id_ok
            && repository_valid(&self.repository)
            && self.schema_version == SCHEMA
            && self.api_version > 0
            && label(&self.name, 64)
            && label(&self.description, 300)
            && label(&self.category, 24)
            && !self.platforms.is_empty()
            && self.platforms.len() <= 3
            && unique(&self.platforms)
            && self.capabilities.len() <= 32
            && unique(&self.capabilities)
            && self
                .capabilities
                .iter()
                .all(|s| permissions::description(s).is_some())
            && self.widgets.len() <= 16
            && self
                .widgets
                .iter()
                .all(|w| identifier(&w.id) && label(&w.name, 48))
            && unique(&self.widgets.iter().map(|w| &w.id).collect::<Vec<_>>())
            && self.version.pre.is_empty()
            && self.version.build.is_empty()
            && self.min_host_version.pre.is_empty()
            && self.min_host_version.build.is_empty()
            && self.valid_release()
    }

    fn valid_release(&self) -> bool {
        let Some(release) = &self.release else {
            return self.runtime == Runtime::Builtin;
        };
        if self.runtime == Runtime::Builtin
            || release.tag != format!("{}-v{}", self.id, self.version)
            || release.assets.is_empty()
            || release.assets.len() > 6
        {
            return false;
        }
        let mut names = HashSet::new();
        let mut targets = vec![];
        for a in &release.assets {
            if !self.platforms.contains(&a.platform)
                || !matches!(a.arch.as_str(), "x86_64" | "aarch64")
                || !a.name.ends_with(".zip")
                || a.name.len() > 180
                || a.name.starts_with('.')
                || !a
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                || !names.insert(&a.name)
                || a.size == 0
                || a.sha256.len() != 64
                || !a.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return false;
            }
            targets.push((a.platform, &a.arch));
        }
        unique(&targets)
            && self
                .platforms
                .iter()
                .all(|p| release.assets.iter().any(|a| a.platform == *p))
    }
}

impl Registry {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() > LIMIT {
            return Err("插件索引超过 1 MiB".into());
        }
        let index: Self = serde_json::from_slice(data)
            .map_err(|e| format!("索引格式错误（第 {} 行）", e.line()))?;
        if index.schema_version != SCHEMA || index.plugins.is_empty() || index.plugins.len() > 512 {
            return Err("索引协议版本或插件数量不受支持".into());
        }
        let mut ids = HashSet::new();
        for p in &index.plugins {
            if !p.valid() || !ids.insert(&p.id) {
                return Err(format!("第 {} 项清单无效或重复", ids.len() + 1));
            }
        }
        Ok(index)
    }

    pub fn validate_against(&self, local: &Registry) -> Result<(), String> {
        for p in &local.plugins {
            if p.runtime == Runtime::Builtin
                && !self
                    .plugins
                    .iter()
                    .any(|entry| entry.id == p.id && entry.runtime == Runtime::Builtin)
            {
                return Err("索引缺少当前内置插件，已保留原索引".into());
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    #[serde(flatten)]
    manifest: Manifest,
    installed_version: Option<String>,
    previous_version: Option<String>,
    package_hash: Option<String>,
    offline_only: bool,
    update: bool,
    incompatibility: Option<String>,
    permissions: Vec<&'static str>,
    added_permissions: Vec<String>,
}

impl Manifest {
    pub fn listing(self, installed: &[PluginManifest], host: &Version) -> Listing {
        let local = installed.iter().find(|p| p.id == self.id);
        let installed_version = local.map(|p| p.version);
        let update = installed_version
            .and_then(|v| Version::parse(v).ok())
            .is_some_and(|v| self.version.cmp_precedence(&v).is_gt());
        let incompatibility = self.incompatibility(host);
        let permissions = self
            .capabilities
            .iter()
            .filter_map(|s| permissions::description(s))
            .collect();
        let added_permissions = self
            .capabilities
            .iter()
            .filter(|s| local.is_some_and(|p| !p.capabilities.contains(&s.as_str())))
            .cloned()
            .collect();
        Listing {
            manifest: self,
            installed_version: installed_version.map(str::to_owned),
            previous_version: None,
            package_hash: None,
            offline_only: false,
            update,
            incompatibility,
            permissions,
            added_permissions,
        }
    }

    fn incompatibility(&self, host: &Version) -> Option<String> {
        if !self.platforms.contains(&Platform::current()) {
            Some("不支持当前系统".into())
        } else if self.api_version != API {
            Some(format!("需要插件 API v{}", self.api_version))
        } else if &self.min_host_version > host {
            Some(format!("需要 Toolbox {}", self.min_host_version))
        } else if self.release.as_ref().is_some_and(|r| {
            !r.assets
                .iter()
                .any(|a| a.platform == Platform::current() && a.arch == std::env::consts::ARCH)
        }) {
            Some("不支持当前处理器".into())
        } else if self.runtime == Runtime::Native {
            Some("暂不支持安装外部原生插件".into())
        } else if self.runtime == Runtime::Web
            && (!self.capabilities.is_empty() || self.background || !self.widgets.is_empty())
        {
            Some("当前 Web 沙箱仅支持无权限、无后台任务和小组件的工具".into())
        } else if self
            .target_asset()
            .is_some_and(|a| a.size > packages::MAX_PACKAGE as u64)
        {
            Some("安装包超过大小限制".into())
        } else {
            None
        }
    }

    fn target_asset(&self) -> Option<&Asset> {
        self.release
            .as_ref()?
            .assets
            .iter()
            .find(|a| a.platform == Platform::current() && a.arch == std::env::consts::ARCH)
    }
}

#[cfg(test)]
mod tests;
