// Only masked display data goes into the local per-profile cache.
// Never use remembered metadata for login, switching or owner repair.
use crate::{
    auth::{Inventory, Session, Window},
    catalog::Catalog,
    platform::{self, Profile},
    state,
    workspace::AccountInfo,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Summary {
    pub added: i64,
    pub last_used: Option<i64>,
    pub expires: Option<i64>,
    pub masked: Option<String>,
    pub email_key: Option<String>,
    pub plan: Option<String>,
    pub windows: Vec<Window>,
    pub checked: i64,
}
pub type Saved = BTreeMap<String, Summary>;
const FILE: &str = "account-cards.json";
pub fn read(p: &Profile) -> Result<Saved> {
    let path = p.vault.join(FILE);
    if !path.try_exists()? {
        return Ok(Saved::default());
    }
    let mut items: Saved = platform::read(&path)?;
    items.retain(|id, _| id != state::OUT && state::valid_owner(id));
    Ok(items)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Preference {
    pub group: String,
    pub tags: String,
    pub pinned: bool,
    pub hidden: bool,
    pub manual: bool,
}
pub type Preferences = BTreeMap<String, Preference>;
const PREFS: &str = "card-preferences.json";
pub fn preferences(p: &Profile) -> Result<Preferences> {
    let path = p.vault.join(PREFS);
    if !path.try_exists()? {
        return Ok(Preferences::new());
    }
    let prefs: Preferences = platform::read(&path)?;
    ensure!(
        prefs
            .keys()
            .all(|k| state::valid_owner(k) && k != state::OUT),
        "卡片配置异常"
    );
    Ok(prefs)
}

// Caller holds the local profile lock. Preserve independent user choices.
pub fn change(p: &Profile, id: &str, edit: impl FnOnce(&mut Preference)) -> Result<()> {
    ensure!(state::valid_owner(id) && id != state::OUT, "账号标识无效");
    let mut prefs = preferences(p)?;
    let pref = prefs.entry(id.to_owned()).or_default();
    edit(pref);
    if pref == &Preference::default() {
        prefs.remove(id);
    }
    platform::save(&p.vault.join(PREFS), &prefs)
}

pub fn record_expiry(p: &Profile, id: &str, expires: Option<i64>) -> Result<()> {
    let mut cache = read(p)?;
    let item = cache.entry(id.to_owned()).or_default();
    if item.expires != expires {
        item.expires = expires;
        platform::save(&p.vault.join(FILE), &cache)?;
    }
    Ok(())
}

// A local lookup key only. It cannot select a login or authorize any action.
pub fn email_key(p: &Profile, address: &str) -> Option<String> {
    let address = address.trim();
    let (local, domain) = address.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || address.len() > 320
        || domain.contains('@')
        || address.contains(['*', '…', '•'])
        || address.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let normalized = zeroize::Zeroizing::new(address.to_lowercase());
    let input = zeroize::Zeroizing::new(format!(
        "local-email-v1\0{}\0{}",
        p.vault.display(),
        normalized.as_str()
    ));
    Some(platform::hash(input.as_bytes()))
}

pub fn mask(name: &str) -> String {
    let Some((local, host)) = name.rsplit_once('@') else {
        return name.to_owned();
    };
    let mut chars = local.chars();
    let first = chars.next().unwrap_or('*');
    let last = if local.chars().count() > 3 {
        chars.last().unwrap_or('*').to_string()
    } else {
        String::new()
    };
    let domain = host.chars().next().unwrap_or('*');
    let suffix = host
        .rsplit_once('.')
        .map(|(_, t)| format!(".{t}"))
        .unwrap_or_default();
    format!("{first}***{last}@{domain}***{suffix}")
}
pub fn update(saved: &mut Saved, list: &Inventory, now: i64) {
    for item in &list.sessions {
        let Some(owner) = &item.owner else { continue };
        let entry = saved.entry(owner.clone()).or_default();
        if entry.added == 0 {
            entry.added = now;
        }
        entry.last_used = entry.last_used.max(item.last_used);
        if item.name.contains('@') {
            entry.masked = Some(mask(&item.name));
        }
        if item.active && list.desktop_owner.as_ref() == Some(owner) {
            if item.plan.is_some() {
                entry.plan.clone_from(&item.plan);
            }
            if !list.windows.is_empty() {
                entry.windows.clone_from(&list.windows);
                entry.checked = now;
            }
        }
    }
}
pub fn remember(p: &Profile, list: &Inventory) -> Result<()> {
    if p.demo() || !list.sessions.iter().any(|s| s.owner.is_some()) {
        return Ok(());
    }
    let _lock = p.lock()?;
    let mut cache = read(p)?;
    let old = cache.clone();
    update(&mut cache, list, jiff::Timestamp::now().as_second());
    for session in &list.sessions {
        if let Some(owner) = &session.owner
            && let Some(entry) = cache.get_mut(owner)
            && let Some(address) = session.email.as_deref()
        {
            entry.email_key = email_key(p, address);
        }
    }
    let prefs = preferences(p)?;
    cache.retain(|id, _| !prefs.get(id).is_some_and(|pref| pref.hidden));
    if cache != old {
        platform::save(&p.vault.join(FILE), &cache)?;
    }
    Ok(())
}

pub fn remove_locked(p: &Profile, owner: &str) -> Result<()> {
    let mut cache = read(p)?;
    if cache.remove(owner).is_some() {
        platform::save(&p.vault.join(FILE), &cache)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Kind {
    #[default]
    All,
    Current,
    Saved,
    Pending,
    Problem,
    History,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Current => "当前",
            Self::Saved => "可切换",
            Self::Pending => "待授权",
            Self::Problem => "异常",
            Self::History => "历史",
        }
    }
}
pub struct Card<'a> {
    pub owner: Option<&'a str>,
    pub session: Option<&'a Session>,
    pub desktop: Option<&'a AccountInfo>,
    pub summary: Option<&'a Summary>,
    pub alias: Option<&'a str>,
    pub kind: Kind,
    pub login: Option<&'a str>,
    pub copy: Option<crate::logins::LocalCopy>,
    pub preference: Option<&'a Preference>,
}
impl<'a> Card<'a> {
    /// Use the same source for the account page and the home widget.
    pub fn limits(&self, inventory: Option<&'a Inventory>) -> (Option<&'a [Window]>, bool) {
        if self.kind == Kind::Current
            && let Some(list) = inventory
            && !list.windows.is_empty()
        {
            return (Some(&list.windows), false);
        }
        (self.summary.map(|s| s.windows.as_slice()), true)
    }

    pub fn plan(&self) -> Option<&str> {
        self.session
            .and_then(|v| v.plan.as_deref())
            .or_else(|| self.summary?.plan.as_deref())
    }
    pub fn used(&self) -> Option<i64> {
        self.session
            .and_then(|v| v.last_used)
            .max(self.summary.and_then(|v| v.last_used))
    }
    pub fn expiry(&self) -> Option<i64> {
        self.summary?.expires
    }
    pub fn group(&self) -> &str {
        self.preference.map_or("", |p| &p.group)
    }
    pub fn pinned(&self) -> bool {
        self.preference.is_some_and(|p| p.pinned)
    }

    pub fn title(&self, reveal: bool) -> String {
        if let Some(name) = self.session.map(|s| &s.name) {
            if reveal {
                return name.clone();
            }
            return mask(name);
        }
        self.alias
            .map(String::from)
            .or_else(|| self.login.map(str::to_owned))
            .or_else(|| self.summary?.masked.clone())
            .unwrap_or_else(|| format!("账号 {}", state::short(self.owner.unwrap_or_default())))
    }
    #[cfg(test)]
    pub fn matches(&self, filter: Kind, query: &str, reveal: bool) -> bool {
        (filter == Kind::All || self.kind == filter)
            && (query.is_empty()
                || [
                    Some(self.title(reveal).as_str()),
                    self.owner,
                    self.alias,
                    self.plan(),
                    Some(self.group()),
                    self.preference.map(|p| p.tags.as_str()),
                    self.session.and_then(|s| s.workspace.as_deref()),
                    self.summary.and_then(|s| s.masked.as_deref()),
                ]
                .into_iter()
                .flatten()
                .any(|v| v.to_lowercase().contains(query)))
    }
}

pub fn rows<'a>(catalog: &'a Catalog, list: Option<&'a Inventory>) -> Vec<Card<'a>> {
    let mut seen = BTreeSet::new();
    let mut rows = vec![];
    let mut add = |owner: Option<&'a str>, session: Option<&'a Session>| {
        if let Some(id) = owner
            && (id == state::OUT
                || catalog.prefs.get(id).is_some_and(|p| p.hidden)
                || !seen.insert(id))
        {
            return;
        }
        let copy = owner.and_then(|id| catalog.copies.get(id)).copied();
        rows.push(Card {
            copy,
            owner,
            session,
            preference: owner.and_then(|id| catalog.prefs.get(id)),
            desktop: owner.and_then(|id| catalog.accounts.iter().find(|r| r.owner == id)),
            summary: owner.and_then(|id| catalog.cards.get(id)),
            alias: owner
                .and_then(|id| catalog.aliases.get(id))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty()),
            login: owner
                .and_then(|id| catalog.logins.get(id))
                .map(String::as_str),
            kind: match copy {
                _ if session.is_some_and(|s| s.active) => Kind::Current,
                Some(crate::logins::LocalCopy::Present) => Kind::Saved,
                Some(crate::logins::LocalCopy::Unavailable) => Kind::Problem,
                _ if session.is_some()
                    || owner.is_some_and(|id| catalog.logins.contains_key(id)) =>
                {
                    Kind::Pending
                }
                _ => Kind::History,
            },
        });
    };
    if let Some(list) = list {
        for session in &list.sessions {
            add(session.owner.as_deref(), Some(session));
        }
    }
    for id in catalog.logins.keys() {
        add(Some(id), None);
    }
    for row in &catalog.accounts {
        add(Some(&row.owner), None);
    }
    for id in catalog.cards.keys() {
        add(Some(id), None);
    }
    rows
}

pub fn demo_cache() -> Saved {
    let now = jiff::Timestamp::now().as_second();
    let mut cache = Saved::new();
    for (key, email, plan, short, weekly, age) in [
        ("personal", "riley@example.org", "plus", 53, 82, 3600),
        (
            "previous-office",
            "morgan@example.net",
            "team",
            19,
            45,
            7200,
        ),
        (
            "previous-personal",
            "jessie@example.com",
            "plus",
            91,
            68,
            9000,
        ),
    ] {
        cache.insert(
            platform::hash(key.as_bytes()),
            Summary {
                masked: Some(mask(email)),
                email_key: None,
                plan: Some(plan.to_owned()),
                checked: now - age,
                added: now - age,
                last_used: Some(now - age),
                expires: Some(now + if key == "personal" { 3 } else { 20 } * 86400),
                windows: vec![
                    Window {
                        minutes: 300,
                        remaining: short,
                        resets: Some(now + 15000 - age),
                    },
                    Window {
                        minutes: 10080,
                        remaining: weekly,
                        resets: Some(now + 208800 - age),
                    },
                ],
            },
        );
    }
    cache
}
pub fn demo() -> Inventory {
    let now = jiff::Timestamp::now().as_second();
    let current = platform::hash(b"work");
    Inventory {
        desktop_owner: Some(current.clone()),
        sessions: vec![
            Session {
                name: "alex@example.com".into(),
                email: Some("alex@example.com".into()),
                active: true,
                owner: Some(current),
                plan: Some("team".into()),
                workspace: Some("Studio".into()),
                last_used: Some(now - 600),
            },
            Session {
                name: "riley@example.org".into(),
                email: Some("riley@example.org".into()),
                active: false,
                owner: Some(platform::hash(b"personal")),
                workspace: Some("个人账号".into()),
                last_used: Some(now - 86400),
                ..Default::default()
            },
        ],
        windows: vec![
            Window {
                minutes: 300,
                remaining: 74,
                resets: Some(now + 9600),
            },
            Window {
                minutes: 10080,
                remaining: 26,
                resets: Some(now + 369600),
            },
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_live_and_four_desktop_rows_are_four_distinct_cards() {
        let mut catalog = Catalog::default();
        let mut sessions = demo();
        sessions.sessions.truncate(1);
        let owner = sessions.desktop_owner.clone().unwrap();
        for id in [
            owner.clone(),
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64),
        ] {
            catalog.accounts.push(AccountInfo {
                json_current: id.starts_with('a'),
                sqlite_current: id == owner,
                owner: id,
                json_roots: Some(10),
                sqlite_roots: Some(10),
            });
        }
        catalog.aliases.insert("b".repeat(64), "研发".into());
        update(&mut catalog.cards, &sessions, 123);
        let list = rows(&catalog, Some(&sessions));
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].kind, Kind::Current);
        assert!(list[0].desktop.unwrap().sqlite_current);
        assert_eq!(list.iter().filter(|r| r.kind == Kind::History).count(), 3);
        assert!(list[1..].iter().all(|r| r.summary.is_none()));
        assert!(list[0].matches(Kind::Current, "studio", false));
        assert!(!list[0].matches(Kind::History, "", true));
        assert_eq!(
            list.iter()
                .filter(|r| r.matches(Kind::All, "研发", false))
                .count(),
            1
        );
        assert_eq!(list[0].title(false), "a***x@e***.com");
        assert_eq!(list[0].title(true), "alex@example.com");
    }

    #[test]
    fn cache_keeps_only_masked_identity_and_last_known_windows_per_owner() {
        let dir = tempfile::tempdir().unwrap();
        let mut p =
            Profile::local_with_sqlite(Some(dir.path().to_owned()), Some(dir.path().to_owned()))
                .unwrap();
        p.vault = dir.path().join("vault");
        let mut list = demo();
        remember(&p, &list).unwrap();
        let text = std::fs::read_to_string(p.vault.join(FILE)).unwrap();
        assert!(
            !text.contains("alex@example")
                && !text.contains("riley@example")
                && !text.contains("Studio")
        );
        let current = list.desktop_owner.clone().unwrap();
        let other = list.sessions[1].owner.clone().unwrap();
        let mut cache = read(&p).unwrap();
        assert_eq!(cache[&current].windows, list.windows);
        assert!(cache[&other].windows.is_empty());
        list.sessions[0].active = false;
        list.sessions[1].active = true;
        list.desktop_owner = Some(other.clone());
        list.windows[0].remaining = 5;
        update(&mut cache, &list, 456);
        assert_eq!(cache[&current].windows[0].remaining, 74);
        assert_eq!(cache[&other].windows[0].remaining, 5);
        list.windows.clear();
        update(&mut cache, &list, 789);
        assert_eq!(cache[&other].checked, 456);
        let catalog = Catalog {
            cards: cache,
            ..Default::default()
        };
        let history = rows(&catalog, None);
        assert_eq!(history.len(), 2);
        assert!(
            history
                .iter()
                .all(|r| r.kind == Kind::History && r.title(true).contains("***"))
        );
    }

    #[test]
    fn no_deduplication_by_email_or_display_name() {
        let mut list = demo();
        list.sessions[1].name = list.sessions[0].name.clone();
        list.sessions[0].owner = None;
        list.sessions[1].owner = None;
        let catalog = Catalog::default();
        let cards = rows(&catalog, Some(&list));
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[1].kind, Kind::Pending);
    }

    #[test]
    fn email_key_normalizes_only_a_valid_complete_address() {
        let dir = tempfile::tempdir().unwrap();
        let p =
            Profile::local_with_sqlite(Some(dir.path().to_owned()), Some(dir.path().to_owned()))
                .unwrap();
        assert_eq!(
            email_key(&p, " User@Example.ORG "),
            email_key(&p, "user@example.org")
        );
        assert!(email_key(&p, "u***@example.org").is_none());
        assert!(email_key(&p, "user@example.org\nother").is_none());
        assert!(email_key(&p, "user@example.org").is_some());
    }
}
