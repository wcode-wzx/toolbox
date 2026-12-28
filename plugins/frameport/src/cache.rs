// The camera mutex serializes lookups, writes, eviction and manual clearing.
// An entry is usable only for the metadata from a live listing of this camera.
use crate::{library, Photo, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

const LIMIT: u64 = 10 * 1024 * 1024 * 1024;

struct Entry {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
}

pub struct Cache {
    root: PathBuf,
    entries: HashMap<String, Entry>,
    bytes: u64,
    limit: u64,
}

pub fn open() -> Result<Cache> {
    let root = dirs::cache_dir()
        .ok_or("无法定位缓存目录")?
        .join("app.frameport.desktop")
        .join("photos-v1");
    Cache::new(root, LIMIT)
}

pub fn key(camera: &str, p: &Photo, kind: &str) -> Result<String> {
    let data = serde_json::to_vec(&(camera, p, kind))?;
    Ok(library::hex(&Sha256::digest(data)))
}

fn hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|v| v.is_ascii_hexdigit())
}

impl Cache {
    pub(crate) fn new(root: PathBuf, limit: u64) -> Result<Self> {
        fs::create_dir_all(&root)?;
        if !root.symlink_metadata()?.is_dir() {
            return Err("缓存目录无效".into());
        }
        let mut cache = Cache {
            root,
            entries: HashMap::new(),
            bytes: 0,
            limit,
        };
        for item in fs::read_dir(&cache.root)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            let mut parts = name.split('.');
            let (Some(k), Some(hash), Some(_), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if !hex(k) || !hex(hash) {
                continue;
            }
            let m = item.metadata()?;
            let entry = Entry {
                path: item.path(),
                bytes: m.len(),
                used: m.modified()?,
            };
            cache.track(k, entry);
        }
        cache.trim(limit)?;
        Ok(cache)
    }

    fn track(&mut self, k: &str, entry: Entry) {
        self.bytes += entry.bytes;
        if let Some(old) = self.entries.insert(k.to_string(), entry) {
            self.bytes -= old.bytes;
            let _ = fs::remove_file(old.path);
        }
    }

    pub fn size(&self) -> u64 {
        self.bytes
    }

    pub fn trim(&mut self, target: u64) -> Result<()> {
        if self.bytes <= target {
            return Ok(());
        }
        let mut order: Vec<_> = self
            .entries
            .iter()
            .map(|(k, e)| (e.used, k.clone()))
            .collect();
        order.sort_unstable();
        for (_, k) in order {
            if self.bytes <= target {
                break;
            }
            let entry = &self.entries[&k];
            if let Err(e) = fs::remove_file(&entry.path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(e.into());
                }
            }
            self.bytes -= entry.bytes;
            self.entries.remove(&k);
        }
        Ok(())
    }

    pub fn get(&mut self, k: &str, size: Option<u64>) -> Option<PathBuf> {
        let e = self.entries.get_mut(k)?;
        let meta = e.path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() != e.bytes || size.is_some_and(|n| n != e.bytes) {
            return None;
        }
        let hash = e.path.file_name()?.to_str()?.split('.').nth(1)?;
        if hash != library::digest_hex(&e.path).ok()? {
            return None;
        }
        e.used = SystemTime::now();
        let _ = File::options()
            .write(true)
            .open(&e.path)
            .and_then(|f| f.set_modified(e.used));
        Some(e.path.clone())
    }

    pub fn put(&mut self, k: &str, source: &Path) -> Result<()> {
        let bytes = source.metadata()?.len();
        if bytes == 0 || bytes > self.limit {
            return Ok(());
        }
        let ext = source.extension().and_then(|v| v.to_str()).unwrap_or("bin");
        let path = self
            .root
            .join(format!("{k}.{}.{ext}", library::digest_hex(source)?));
        if self.entries.get(k).is_some_and(|e| e.path == path) {
            self.bytes -= self.entries.remove(k).unwrap().bytes;
        }
        self.trim(self.limit - bytes)?;
        let mut tmp = library::stage(&self.root)?;
        if std::io::copy(&mut File::open(source)?, &mut tmp)? != bytes {
            return Err("缓存写入不完整".into());
        }
        tmp.flush()?;
        tmp.persist(&path)?;
        self.track(
            k,
            Entry {
                path,
                bytes,
                used: SystemTime::now(),
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistent_verified_bounded() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("cache");
        let input = tmp.path().join("image.JPG");
        fs::write(&input, b"abcd")?;
        let p = Photo {
            id: "1".into(),
            name: "image.JPG".into(),
            taken: "2026-01-01".into(),
            size: 4,
        };
        let a = key("camera-a", &p, "full")?;
        let b = key("camera-b", &p, "full")?;
        assert_ne!(a, b);
        Cache::new(root.clone(), 6)?.put(&a, &input)?;
        let mut c = Cache::new(root, 6)?;
        assert!(c.get(&b, None).is_none());
        assert!(c.get(&a, Some(5)).is_none());
        let file = c.get(&a, Some(4)).unwrap();
        fs::write(file, b"fake")?;
        assert!(c.get(&a, None).is_none());
        c.put(&a, &input)?;
        assert!(c.get(&a, None).is_some());
        c.put(&b, &input)?;
        assert!(c.get(&a, None).is_none());
        assert_eq!(c.size(), 4);
        c.trim(0)?;
        assert_eq!(fs::read(input)?, b"abcd");
        Ok(())
    }
}
