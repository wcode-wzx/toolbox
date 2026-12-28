//! Offline release signing. The signing key never enters the app bundle.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use minisign::{KeyPair, SecretKey, SecretKeyBox};
use std::{env, fs, io::Write, path::Path};
use toolbox_updater::{atomic, digest, platform, Artifact, Feed, Signed};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn sign(key: &SecretKey, bytes: &[u8], comment: &str) -> Result<String> {
    Ok(B64.encode(minisign::sign(None, key, bytes, Some(comment), None)?.to_bytes()))
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [action, channel, folder, id, file] = args.as_slice() {
        if action == "verify" {
            let dir = Path::new(folder);
            let public = fs::read_to_string(dir.join("public.key"))?;
            let saved: Signed =
                serde_json::from_slice(&fs::read(dir.join(format!("{channel}.json")))?)?;
            saved.check(&public, channel)?;
            let artifact = saved.feed.get(id).ok_or("该组件未登记")?;
            if Path::new(file).file_name().and_then(|name| name.to_str()) != Some(&artifact.name) {
                return Err("更新文件名不匹配".into());
            }
            artifact.verify(&public, &fs::read(file)?)?;
            println!("verified {} {}", id, artifact.version);
            return Ok(());
        }
    }
    let private = env::var("TOOLBOX_SIGNING_KEY_PATH")?;
    if args.first().map(String::as_str) == Some("keygen") {
        let pair = KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)?;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(private)?;
        file.write_all(&pair.sk.to_box(None)?.to_bytes())?;
        file.sync_all()?;
        let mut public = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(args.get(1).ok_or("keygen <public>")?)?;
        writeln!(public, "{}", B64.encode(pair.pk.to_box()?.to_bytes()))?;
        return Ok(());
    }
    let key =
        SecretKey::from_unencrypted_box(SecretKeyBox::from_string(&fs::read_to_string(private)?)?)?;
    let [channel, folder, rest @ ..] = args.as_slice() else {
        return Err("stable|beta <directory> [id version minHost file notes]".into());
    };
    let dir = Path::new(folder);
    let public = fs::read_to_string(dir.join("public.key"))?;
    let path = dir.join(format!("{channel}.json"));
    let mut feed = if path.exists() {
        let saved: Signed = serde_json::from_slice(&fs::read(&path)?)?;
        saved.check(&public, channel)?;
        saved.feed
    } else {
        Feed {
            channel: channel.clone(),
            revision: 0,
            artifacts: vec![],
            previous: vec![],
        }
    };
    if !rest.is_empty() {
        let [id, version, min_host, file, notes] = rest else {
            return Err("需要 id version minHost file notes".into());
        };
        let bytes = fs::read(file)?;
        let target = env::var("TOOLBOX_RELEASE_TARGET").unwrap_or_else(|_| platform());
        let mut artifact = Artifact {
            id: id.clone(),
            version: version.parse()?,
            min_host: min_host.parse()?,
            target,
            api: 1,
            name: Path::new(file)
                .file_name()
                .ok_or("文件名无效")?
                .to_str()
                .ok_or("文件名无效")?
                .into(),
            size: bytes.len() as u64,
            sha256: digest(&bytes),
            signature: String::new(),
            notes: notes.clone(),
        };
        artifact.validate()?;
        artifact.signature = sign(&key, &bytes, &artifact.comment())?;
        if feed
            .artifacts
            .iter()
            .any(|a| a.id == *id && a.target == artifact.target && a.version >= artifact.version)
        {
            return Err("请提升版本".into());
        }
        if id == "toolbox" {
            feed.previous.retain(|a| a.target != artifact.target);
            if let Some(old) = feed
                .artifacts
                .iter()
                .find(|a| a.id == *id && a.target == artifact.target)
            {
                feed.previous.push(old.clone());
            }
        }
        feed.artifacts
            .retain(|a| a.id != *id || a.target != artifact.target);
        feed.artifacts.push(artifact);
    }
    feed.revision += 1;
    let signature = sign(
        &key,
        &serde_json::to_vec(&feed)?,
        &format!("toolbox-feed-v1:{channel}"),
    )?;
    let signed = Signed { feed, signature };
    signed.check(&public, channel)?;
    atomic(&path, &serde_json::to_vec_pretty(&signed)?, false)?;
    println!("{} #{}", path.display(), signed.feed.revision);
    Ok(())
}
