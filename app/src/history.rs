use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread;

use rusqlite::{params, Connection};
use serde_json::Value;
use url::Url;

pub(crate) mod pdf;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
pub(crate) const RETENTION_MS: i64 = 90 * DAY_MS;
const MAX_CANDIDATES: usize = 200;
const MAX_SEARCH_SUGGESTIONS: usize = 5;
const LIST_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub inline: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub time: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisitPage {
    pub items: Vec<Visit>,
    pub more: bool,
}

type SuggestReply = Box<dyn FnOnce(&mut crate::host::Host, Vec<Hit>) + Send>;
type ListReply = Box<dyn FnOnce(&mut crate::host::Host, VisitPage) + Send>;
type ImportReply = Box<dyn FnOnce(&mut crate::host::Host, usize) + Send>;

enum Cmd {
    Pdf(pdf::Request),
    Visit { profile: String, url: String, title: String, time: i64, typed: bool },
    Title { profile: String, url: String, title: String },
    Suggest { profile: String, q: String, limit: usize, reply: SuggestReply },
    List { profile: String, q: String, before: Option<i64>, limit: usize, reply: ListReply },
    Delete { profile: String, url: String },
    Clear { profile: String, since: Option<i64> },
    DeleteProfile { profile: String },
    Import { profile: String, urls: Vec<crate::import::ImportedUrl>, reply: ImportReply },
}

pub struct History {
    tx: Sender<Cmd>,
}

impl History {
    pub fn start(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        if let Err(error) = thread::Builder::new().name("mirage-history".into()).spawn(move || run(path, rx)) {
            eprintln!("[history] worker could not start: {error}");
        }
        Self { tx }
    }

    pub fn visit(&self, profile: String, url: String, title: String, time: i64, typed: bool) {
        let _ = self.tx.send(Cmd::Visit { profile, url, title, time, typed });
    }

    pub fn title(&self, profile: String, url: String, title: String) {
        let _ = self.tx.send(Cmd::Title { profile, url, title });
    }

    pub fn suggest(
        &self,
        profile: String,
        q: String,
        limit: usize,
        reply: impl FnOnce(&mut crate::host::Host, Vec<Hit>) + Send + 'static,
    ) {
        let _ = self.tx.send(Cmd::Suggest { profile, q, limit, reply: Box::new(reply) });
    }

    pub fn list(
        &self,
        profile: String,
        q: String,
        before: Option<i64>,
        limit: usize,
        reply: impl FnOnce(&mut crate::host::Host, VisitPage) + Send + 'static,
    ) {
        let _ = self.tx.send(Cmd::List { profile, q, before, limit: limit.clamp(1, LIST_LIMIT), reply: Box::new(reply) });
    }

    pub fn delete(&self, profile: String, url: String) {
        let _ = self.tx.send(Cmd::Delete { profile, url });
    }

    pub fn clear(&self, profile: String, since: Option<i64>) {
        let _ = self.tx.send(Cmd::Clear { profile, since });
    }

    pub fn delete_profile(&self, profile: String) {
        let _ = self.tx.send(Cmd::DeleteProfile { profile });
    }

    pub fn import(
        &self,
        profile: String,
        urls: Vec<crate::import::ImportedUrl>,
        reply: impl FnOnce(&mut crate::host::Host, usize) + Send + 'static,
    ) {
        let _ = self.tx.send(Cmd::Import { profile, urls, reply: Box::new(reply) });
    }
}

fn run(path: PathBuf, rx: mpsc::Receiver<Cmd>) {
    let mut db = match Database::open(&path) {
        Ok(db) => Some(db),
        Err(error) => {
            eprintln!("[history] database disabled: {error}");
            None
        }
    };
    while let Ok(command) = rx.recv() {
        match command {
            Cmd::Pdf(request) => {
                if let Some(db) = &db {
                    if let Err(error) = request.run(&db.conn) {
                        eprintln!("[history] PDF position failed: {error}");
                    }
                }
            }
            Cmd::Visit { profile, url, title, time, typed } => {
                if let Some(db) = db.as_mut() {
                    if let Err(error) = db.visit(&profile, &url, &title, time, typed) {
                        eprintln!("[history] visit failed: {error}");
                    }
                }
            }
            Cmd::Title { profile, url, title } => {
                if let Some(db) = db.as_mut() {
                    if let Err(error) = db.title(&profile, &url, &title) {
                        eprintln!("[history] title update failed: {error}");
                    }
                }
            }
            Cmd::Suggest { profile, q, limit, reply } => {
                let hits = match db.as_mut().map(|db| db.suggest(&profile, &q, limit, now_ms())) {
                    Some(Ok(hits)) => hits,
                    Some(Err(error)) => {
                        eprintln!("[history] suggestions failed: {error}");
                        Vec::new()
                    }
                    None => Vec::new(),
                };
                crate::host::post(move |host| reply(host, hits));
            }
            Cmd::List { profile, q, before, limit, reply } => {
                let page = match db.as_mut().map(|db| db.list(&profile, &q, before, limit)) {
                    Some(Ok(page)) => page,
                    Some(Err(error)) => {
                        eprintln!("[history] list failed: {error}");
                        VisitPage { items: Vec::new(), more: false }
                    }
                    None => VisitPage { items: Vec::new(), more: false },
                };
                crate::host::post(move |host| reply(host, page));
            }
            Cmd::Delete { profile, url } => {
                if let Some(db) = db.as_mut() {
                    if let Err(error) = db.delete(&profile, &url) {
                        eprintln!("[history] delete failed: {error}");
                    }
                }
            }
            Cmd::Clear { profile, since } => {
                if let Some(db) = db.as_mut() {
                    if let Err(error) = db.clear(&profile, since) {
                        eprintln!("[history] clear failed: {error}");
                    }
                }
            }
            Cmd::DeleteProfile { profile } => {
                if let Some(db) = db.as_mut() {
                    if let Err(error) = db.delete_profile(&profile) {
                        eprintln!("[history] profile delete failed: {error}");
                    }
                }
            }
            Cmd::Import { profile, urls, reply } => {
                let count = match db.as_mut().map(|db| db.import(&profile, &urls)) {
                    Some(Ok(count)) => count,
                    Some(Err(error)) => {
                        eprintln!("[history] import failed: {error}");
                        0
                    }
                    None => 0,
                };
                crate::host::post(move |host| reply(host, count));
            }
        }
    }
}

struct Database {
    conn: Connection,
}

#[derive(Clone, Debug)]
struct Candidate {
    url: String,
    title: String,
    visit_count: u64,
    typed_count: u64,
    last_visit: i64,
}

impl Database {
    fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let conn = Connection::open(path).map_err(|error| error.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(|error| error.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL").map_err(|error| error.to_string())?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0)).map_err(|error| error.to_string())?;
        if version > 1 {
            return Err(format!("unsupported schema version {version}"));
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS urls (
                profile TEXT NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                visit_count INTEGER NOT NULL,
                typed_count INTEGER NOT NULL DEFAULT 0,
                last_visit INTEGER NOT NULL,
                PRIMARY KEY(profile, url)
            );
            CREATE TABLE IF NOT EXISTS visits (
                id INTEGER PRIMARY KEY,
                profile TEXT NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                time INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS visits_profile_time ON visits(profile, time DESC);
            CREATE TABLE IF NOT EXISTS pdf_positions (
                profile TEXT NOT NULL,
                document BLOB NOT NULL,
                page INTEGER NOT NULL,
                offset REAL NOT NULL,
                time INTEGER NOT NULL,
                PRIMARY KEY(profile, document)
            );",
        )
        .map_err(|error| error.to_string())?;
        if version == 0 {
            conn.pragma_update(None, "user_version", 1).map_err(|error| error.to_string())?;
        }
        let db = Self { conn };
        db.prune_old(now_ms())?;
        Ok(db)
    }

    fn visit(&mut self, profile: &str, url: &str, title: &str, time: i64, typed: bool) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO visits(profile, url, title, time) VALUES (?1, ?2, ?3, ?4)",
            params![profile, url, title, time],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO urls(profile, url, title, visit_count, typed_count, last_visit)
             VALUES (?1, ?2, ?3, 1, ?4, ?5)
             ON CONFLICT(profile, url) DO UPDATE SET
                 title = CASE WHEN excluded.title = '' THEN urls.title ELSE excluded.title END,
                 visit_count = urls.visit_count + 1,
                 typed_count = urls.typed_count + excluded.typed_count,
                 last_visit = MAX(urls.last_visit, excluded.last_visit)",
            params![profile, url, title, i64::from(typed), time],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn title(&mut self, profile: &str, url: &str, title: &str) -> Result<(), String> {
        self.conn
            .execute("UPDATE urls SET title = ?1 WHERE profile = ?2 AND url = ?3", params![title, profile, url])
            .map_err(|error| error.to_string())?;
        self.conn
            .execute("UPDATE visits SET title = ?1 WHERE profile = ?2 AND url = ?3", params![title, profile, url])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn suggest(&self, profile: &str, q: &str, limit: usize, now: i64) -> Result<Vec<Hit>, String> {
        let pattern = like_pattern(q);
        let mut statement = self
            .conn
            .prepare(r"SELECT url, title, visit_count, typed_count, last_visit
                      FROM urls
                      WHERE profile = ?1 AND (url LIKE ?2 ESCAPE '\' OR title LIKE ?2 ESCAPE '\')
                      ORDER BY last_visit DESC LIMIT ?3")
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map(params![profile, pattern, MAX_CANDIDATES as i64], |row| {
                Ok(Candidate {
                    url: row.get(0)?,
                    title: row.get(1)?,
                    visit_count: row.get::<_, i64>(2)?.max(0) as u64,
                    typed_count: row.get::<_, i64>(3)?.max(0) as u64,
                    last_visit: row.get(4)?,
                })
            })
            .map_err(|error| error.to_string())?;
        let candidates = rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
        Ok(rank_candidates(candidates, q, limit, now))
    }

    fn list(&self, profile: &str, q: &str, before: Option<i64>, limit: usize) -> Result<VisitPage, String> {
        let limit = limit.clamp(1, 200);
        let pattern = (!q.is_empty()).then(|| like_pattern(q));
        let mut statement = self
            .conn
            .prepare(
                r"SELECT url, title, time FROM visits
                  WHERE profile = ?1
                    AND (?2 IS NULL OR url LIKE ?2 ESCAPE '\' OR title LIKE ?2 ESCAPE '\')
                    AND (?3 IS NULL OR time < ?3)
                  ORDER BY time DESC, id DESC LIMIT ?4",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map(params![profile, pattern, before, (limit + 1) as i64], |row| {
                Ok(Visit { url: row.get(0)?, title: row.get(1)?, time: row.get(2)? })
            })
            .map_err(|error| error.to_string())?;
        let mut items = rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
        let more = items.len() > limit;
        items.truncate(limit);
        Ok(VisitPage { items, more })
    }

    fn delete(&mut self, profile: &str, url: &str) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|error| error.to_string())?;
        if let Some(document) = pdf::document_key(url) {
            tx.execute("DELETE FROM pdf_positions WHERE profile = ?1 AND document = ?2", params![profile, document])
                .map_err(|error| error.to_string())?;
        }
        tx.execute("DELETE FROM visits WHERE profile = ?1 AND url = ?2", params![profile, url])
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM urls WHERE profile = ?1 AND url = ?2", params![profile, url])
            .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn clear(&mut self, profile: &str, since: Option<i64>) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM pdf_positions WHERE profile = ?1 AND (?2 IS NULL OR time >= ?2)", params![profile, since])
            .map_err(|error| error.to_string())?;
        if let Some(since) = since {
            tx.execute("DELETE FROM visits WHERE profile = ?1 AND time >= ?2", params![profile, since])
                .map_err(|error| error.to_string())?;
        } else {
            tx.execute("DELETE FROM visits WHERE profile = ?1", [profile]).map_err(|error| error.to_string())?;
        }
        tx.execute(
            "DELETE FROM urls WHERE profile = ?1 AND NOT EXISTS
             (SELECT 1 FROM visits WHERE visits.profile = urls.profile AND visits.url = urls.url)",
            [profile],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn delete_profile(&mut self, profile: &str) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM pdf_positions WHERE profile = ?1", [profile]).map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM visits WHERE profile = ?1", [profile]).map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM urls WHERE profile = ?1", [profile]).map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn import(&mut self, profile: &str, urls: &[crate::import::ImportedUrl]) -> Result<usize, String> {
        let tx = self.conn.transaction().map_err(|error| error.to_string())?;
        for item in urls {
            tx.execute(
                "INSERT INTO urls(profile, url, title, visit_count, typed_count, last_visit)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(profile, url) DO UPDATE SET
                     visit_count = max(visit_count, excluded.visit_count),
                     typed_count = max(typed_count, excluded.typed_count),
                     last_visit = max(last_visit, excluded.last_visit),
                     title = CASE WHEN title = '' THEN excluded.title ELSE title END",
                params![profile, item.url, item.title, item.visit_count, item.typed_count, item.last_visit_ms],
            )
            .map_err(|error| error.to_string())?;
            for time in &item.visits {
                tx.execute(
                    "INSERT INTO visits(profile, url, title, time)
                     SELECT ?1, ?2, ?3, ?4
                     WHERE NOT EXISTS (
                         SELECT 1 FROM visits WHERE profile = ?1 AND url = ?2 AND time = ?4
                     )",
                    params![profile, item.url, item.title, time],
                )
                .map_err(|error| error.to_string())?;
            }
        }
        tx.commit().map_err(|error| error.to_string())?;
        Ok(urls.len())
    }

    fn prune_old(&self, now: i64) -> Result<(), String> {
        let cutoff = now.saturating_sub(RETENTION_MS);
        let tx = self.conn.unchecked_transaction().map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM visits WHERE time < ?1", [cutoff]).map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM pdf_positions WHERE time < ?1", [cutoff]).map_err(|error| error.to_string())?;
        tx.execute(
            "DELETE FROM urls WHERE NOT EXISTS
             (SELECT 1 FROM visits WHERE visits.profile = urls.profile AND visits.url = urls.url)",
            [],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }
}

fn rank_candidates(candidates: Vec<Candidate>, q: &str, limit: usize, now: i64) -> Vec<Hit> {
    let query = q.trim();
    if query.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut scored: Vec<(f64, Candidate, Option<String>)> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let quality = match_quality(query, &candidate);
            if quality == 0.0 {
                return None;
            }
            let age_days = now.saturating_sub(candidate.last_visit) as f64 / DAY_MS as f64;
            let recency = if age_days <= 4.0 {
                1.0
            } else if age_days <= 14.0 {
                0.7
            } else if age_days <= 31.0 {
                0.5
            } else if age_days <= 90.0 {
                0.3
            } else {
                0.0
            };
            let frecency = ((candidate.visit_count as f64).ln_1p()
                + 2.0 * (candidate.typed_count as f64).ln_1p())
                * recency;
            let score = quality * (1.0 + frecency);
            let inline = inline_completion(q, &candidate.url, candidate.typed_count, candidate.visit_count);
            Some((score, candidate, inline))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.last_visit.cmp(&a.1.last_visit)));
    let inline = scored.iter().find_map(|(_, _, inline)| inline.clone());
    let mut seen = HashSet::new();
    let mut hits: Vec<_> = scored
        .into_iter()
        .filter(|(_, candidate, _)| seen.insert(candidate.url.clone()))
        .take(limit)
        .map(|(_, candidate, _)| Hit { url: candidate.url, title: candidate.title, inline: None })
        .collect();
    if let Some(first) = hits.first_mut() {
        first.inline = inline;
    }
    hits
}

fn match_quality(query: &str, candidate: &Candidate) -> f64 {
    let query = strip_scheme_and_www(query);
    if query.is_empty() {
        return 0.0;
    }
    if let Some((host, path)) = host_path(&candidate.url) {
        if host.starts_with(&query) {
            return 100.0;
        }
        if word_prefix(&candidate.title, &query) || word_prefix(&path, &query) {
            return 70.0;
        }
    }
    if candidate.url.to_ascii_lowercase().contains(&query)
        || candidate.title.to_ascii_lowercase().contains(&query)
    {
        40.0
    } else {
        0.0
    }
}

fn word_prefix(text: &str, query: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|word| word.to_ascii_lowercase().starts_with(query))
}

fn host_path(raw_url: &str) -> Option<(String, String)> {
    let url = Url::parse(raw_url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    Some((host, url.path().to_ascii_lowercase()))
}

fn strip_scheme_and_www(value: &str) -> String {
    let value = value.trim();
    let scheme_len = if value.get(..8).is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://")) {
        8
    } else if value.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://")) {
        7
    } else {
        0
    };
    let value = &value[scheme_len..];
    let value = if value.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("www.")) { &value[4..] } else { value };
    value.to_ascii_lowercase()
}

fn inline_completion(q: &str, raw_url: &str, typed_count: u64, visit_count: u64) -> Option<String> {
    if typed_count == 0 && visit_count < 3 {
        return None;
    }
    let query = q.to_ascii_lowercase();
    if query.trim().is_empty() || query.chars().any(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(raw_url).ok()?;
    let mut host = url.host_str()?.to_ascii_lowercase();
    if let Some(stripped) = host.strip_prefix("www.") {
        host = stripped.to_string();
    }
    if let Some(port) = url.port() {
        host.push(':');
        host.push_str(&port.to_string());
    }
    let full = format!("{host}{}", url.path().to_ascii_lowercase());
    if !full.starts_with(&query) {
        return None;
    }
    if query.len() <= host.len() {
        Some(host)
    } else {
        Some(full)
    }
}

fn like_pattern(q: &str) -> String {
    let escaped = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

pub fn recordable_url(raw_url: &str) -> Option<String> {
    let raw_url = raw_url.trim();
    let candidate = if raw_url.starts_with("https://mirage.pdf/") {
        let wrapper = Url::parse(raw_url).ok()?;
        wrapper.query_pairs().find(|(key, _)| key == "src")?.1.into_owned()
    } else {
        raw_url.to_string()
    };
    let parsed = Url::parse(&candidate).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| candidate)
}

pub fn recordable(raw_url: &str, is_error_page: bool, profile: &str, agent_space: bool) -> Option<String> {
    if is_error_page || agent_space || profile.starts_with("agent-") {
        return None;
    }
    recordable_url(raw_url)
}

pub fn duplicate_visit(last: Option<(&str, u64)>, url: &str, now: u64) -> bool {
    last.is_some_and(|(last_url, last_time)| last_url == url && now.saturating_sub(last_time) < 2_000)
}

pub fn should_send_search_suggestions(input: &str, enabled: bool, agent_space: bool, engine: &str) -> bool {
    let query = input.trim();
    if !enabled || agent_space || query.is_empty() {
        return false;
    }
    let lower = query.to_ascii_lowercase();
    if ["mirage:", "file:", "about:"].iter().any(|prefix| lower.starts_with(prefix)) {
        return false;
    }
    crate::omnibox::resolve_with(query, engine) == crate::omnibox::search(query, engine)
}

pub fn search_suggestion_url(engine: &str, query: &str) -> Option<String> {
    let (base, key) = match engine {
        "bing" => ("https://api.bing.com/osjson.aspx", "query"),
        "duckduckgo" => ("https://duckduckgo.com/ac/", "q"),
        "brave" => ("https://search.brave.com/api/suggest", "q"),
        _ => ("https://suggestqueries.google.com/complete/search", "q"),
    };
    let mut url = Url::parse(base).ok()?;
    {
        let mut pairs = url.query_pairs_mut();
        if engine == "google" || !matches!(engine, "bing" | "duckduckgo" | "brave") {
            pairs.append_pair("client", "firefox");
        }
        if engine == "duckduckgo" {
            pairs.append_pair("type", "list");
        }
        pairs.append_pair(key, query);
    }
    Some(url.to_string())
}

pub fn parse_search_suggestions(bytes: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else { return Vec::new() };
    let Some(array) = value.as_array() else { return Vec::new() };
    let values: Vec<String> = if let Some(items) = array.get(1).and_then(Value::as_array) {
        items.iter().filter_map(Value::as_str).map(str::to_string).collect()
    } else if array.iter().all(Value::is_string) {
        array.iter().filter_map(Value::as_str).map(str::to_string).collect()
    } else {
        array
            .iter()
            .filter_map(|item| item.get("phrase").and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    let mut seen = HashSet::new();
    values
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && seen.insert(value.to_ascii_lowercase()))
        .take(MAX_SEARCH_SUGGESTIONS)
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis().min(i64::MAX as u128) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "mirage-history-{name}-{}-{}.sqlite",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn remove_db(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    }

    fn candidate(url: &str, title: &str, visits: u64, typed: u64, last_visit: i64) -> Candidate {
        Candidate {
            url: url.into(),
            title: title.into(),
            visit_count: visits,
            typed_count: typed,
            last_visit,
        }
    }

    #[test]
    fn ranking_prefers_host_prefix_and_frecency() {
        let now = 100 * DAY_MS;
        let hits = rank_candidates(
            vec![
                candidate("https://example.com/guide", "Guide", 1, 0, now),
                candidate("https://other.test/example", "Example guide", 1, 0, now),
                candidate("https://other.test/fooexample", "Substring", 1, 0, now),
            ],
            "example",
            5,
            now,
        );
        assert_eq!(hits[0].url, "https://example.com/guide");
        assert_eq!(hits[1].url, "https://other.test/example");
        assert_eq!(hits[2].url, "https://other.test/fooexample");
        assert_eq!(hits.len(), 3);
        assert_eq!(
            match_quality("HTTPS://WWW.EXAMPLE.COM", &candidate("https://example.com/", "", 1, 0, now)),
            100.0
        );
    }

    #[test]
    fn ranking_uses_visit_and_typed_counts() {
        let now = 100 * DAY_MS;
        let hits = rank_candidates(
            vec![
                candidate("https://example.com/one", "", 1, 0, now),
                candidate("https://example.net/typed", "", 1, 1, now),
                candidate("https://example.org/frequent", "", 10, 0, now),
            ],
            "example",
            5,
            now,
        );
        assert_eq!(hits[0].url, "https://example.org/frequent");
        assert_eq!(hits[1].url, "https://example.net/typed");
        assert_eq!(hits[2].url, "https://example.com/one");
    }

    #[test]
    fn ranking_applies_recency_buckets() {
        let now = 100 * DAY_MS;
        let candidates = [4, 5, 14, 15, 31, 32, 90, 91]
            .into_iter()
            .map(|age| candidate(&format!("https://example.com/{age}"), "", 1, 0, now - age * DAY_MS))
            .collect();
        let hits = rank_candidates(candidates, "example", 10, now);
        assert_eq!(
            hits.iter().map(|hit| hit.url.as_str()).collect::<Vec<_>>(),
            vec![
                "https://example.com/4",
                "https://example.com/5",
                "https://example.com/14",
                "https://example.com/15",
                "https://example.com/31",
                "https://example.com/32",
                "https://example.com/90",
                "https://example.com/91",
            ]
        );
    }

    #[test]
    fn inline_completion_requires_prefix_and_usage() {
        assert_eq!(inline_completion("exa", "https://www.example.com/path", 1, 1), Some("example.com".into()));
        assert_eq!(
            inline_completion("example.com/p", "https://example.com/path", 0, 3),
            Some("example.com/path".into())
        );
        assert_eq!(inline_completion("example.com/p", "https://example.com/path", 0, 2), None);
        assert_eq!(inline_completion("example.com z", "https://example.com/path", 2, 2), None);
        assert_eq!(inline_completion("exa ", "https://example.com/path", 1, 1), None);
        assert_eq!(inline_completion("exa", "https://example.com/path", 0, 2), None);
    }

    #[test]
    fn like_search_escapes_wildcards_and_backslash() {
        assert_eq!(like_pattern(r"100%_\path"), r"%100\%\_\\path%");
    }

    #[test]
    fn like_search_treats_wildcards_as_literals() {
        let path = temp_path("like");
        let mut db = Database::open(&path).unwrap();
        let now = now_ms();
        db.visit("", "https://example.com/100%_done", "literal", now, false).unwrap();
        db.visit("", "https://example.com/100Xdone", "wildcard", now + 1, false).unwrap();
        let hits = db.suggest("", "100%_", 10, now + 1).unwrap();
        assert_eq!(hits.iter().map(|hit| hit.url.as_str()).collect::<Vec<_>>(), vec!["https://example.com/100%_done"]);
        drop(db);
        remove_db(&path);
    }

    #[test]
    fn record_filter_accepts_web_urls_and_unwraps_pdf_source() {
        assert_eq!(recordable("https://example.com/", false, "", false).as_deref(), Some("https://example.com/"));
        assert_eq!(
            recordable("https://mirage.pdf/pdf.html?src=https%3A%2F%2Fexample.com%2Fdoc.pdf", false, "", false).as_deref(),
            Some("https://example.com/doc.pdf")
        );
        for url in ["about:blank", "data:text/html,x", "mirage://history", "chrome-extension://id/page.html", "file:///tmp/a.pdf"] {
            assert_eq!(recordable(url, false, "", false), None);
        }
        assert_eq!(recordable("https://example.com/", true, "", false), None);
        assert_eq!(recordable("https://example.com/", false, "agent-qa", false), None);
        assert_eq!(recordable("https://example.com/", false, "", true), None);
    }

    #[test]
    fn duplicate_visit_collapses_same_tab_chatter() {
        assert!(duplicate_visit(Some(("https://example.com/", 1_000)), "https://example.com/", 2_999));
        assert!(!duplicate_visit(Some(("https://example.com/", 1_000)), "https://example.com/", 3_000));
        assert!(!duplicate_visit(Some(("https://example.com/", 1_000)), "https://other.test/", 1_500));
        assert!(!duplicate_visit(None, "https://example.com/", 1_500));
    }

    #[test]
    fn search_suggestions_only_run_for_search_queries() {
        assert!(should_send_search_suggestions("hello world", true, false, "google"));
        assert!(!should_send_search_suggestions("example.com/path", true, false, "google"));
        assert!(!should_send_search_suggestions("https://example.com", true, false, "google"));
        assert!(!should_send_search_suggestions("about:blank", true, false, "google"));
        assert!(!should_send_search_suggestions("file:///C:/note.txt", true, false, "google"));
        assert!(!should_send_search_suggestions("mirage://history", true, false, "google"));
        assert!(!should_send_search_suggestions("hello", false, false, "google"));
        assert!(!should_send_search_suggestions("hello", true, true, "google"));
    }

    #[test]
    fn parses_opensearch_and_duckduckgo_suggestions_defensively() {
        assert_eq!(
            parse_search_suggestions(br#"["rust",["rust book","rust language"]]"#),
            vec!["rust book", "rust language"]
        );
        assert_eq!(
            parse_search_suggestions(br#"["duckduckgo result","another result"]"#),
            vec!["duckduckgo result", "another result"]
        );
        assert_eq!(
            parse_search_suggestions(br#"[{"phrase":"rust book"},{"phrase":"rust language"}]"#),
            vec!["rust book", "rust language"]
        );
        assert!(parse_search_suggestions(b"not json").is_empty());
        assert!(parse_search_suggestions(br#"["q",null]"#).is_empty());
    }

    #[test]
    fn schema_visit_suggest_list_clear_and_delete_round_trip() {
        let path = temp_path("roundtrip");
        let db = Database::open(&path).unwrap();
        let version: i64 = db.conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
        assert_eq!(version, 1);
        let now = now_ms();
        drop(db);
        let mut db = Database::open(&path).unwrap();
        db.visit("", "https://example.com/one", "One", now, true).unwrap();
        db.visit("", "https://example.com/one", "One updated", now + 1, false).unwrap();
        db.visit("work", "https://example.com/one", "Work", now + 2, false).unwrap();
        let hits = db.suggest("", "example", 8, now + 2).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.com/one");
        let count: i64 = db.conn.query_row("SELECT visit_count FROM urls WHERE profile = ''", [], |row| row.get(0)).unwrap();
        let typed_count: i64 = db.conn.query_row("SELECT typed_count FROM urls WHERE profile = ''", [], |row| row.get(0)).unwrap();
        assert_eq!((count, typed_count), (2, 1));
        let first_page = db.list("", "", None, 1).unwrap();
        assert_eq!(first_page.items.len(), 1);
        assert!(first_page.more);
        let second_page = db.list("", "", Some(first_page.items[0].time), 1).unwrap();
        assert_eq!(second_page.items.len(), 1);
        assert!(!second_page.more);
        let page = db.list("", "", None, 10).unwrap();
        assert_eq!(page.items.len(), 2);
        assert!(!page.more);
        db.title("", "https://example.com/one", "Renamed").unwrap();
        assert_eq!(db.list("", "", None, 10).unwrap().items[0].title, "Renamed");
        db.clear("", Some(now + 1)).unwrap();
        assert_eq!(db.list("", "", None, 10).unwrap().items.len(), 1);
        db.delete("", "https://example.com/one").unwrap();
        assert!(db.list("", "", None, 10).unwrap().items.is_empty());
        db.delete_profile("work").unwrap();
        let work_count: i64 = db.conn.query_row("SELECT COUNT(*) FROM urls WHERE profile = 'work'", [], |row| row.get(0)).unwrap();
        assert_eq!(work_count, 0);
        drop(db);
        remove_db(&path);
    }

    #[test]
    fn import_is_idempotent_for_url_and_visit_rows() {
        let path = temp_path("import");
        let mut db = Database::open(&path).unwrap();
        db.visit("work", "https://import.example/", "", 15, true).unwrap();
        let urls = vec![crate::import::ImportedUrl {
            url: "https://import.example/".into(),
            title: "Imported".into(),
            visit_count: 4,
            typed_count: 2,
            last_visit_ms: 20,
            visits: vec![10, 20, 20],
        }];
        assert_eq!(db.import("work", &urls).unwrap(), 1);
        db.title("work", "https://import.example/", "Saved title").unwrap();
        assert_eq!(db.import("work", &urls).unwrap(), 1);
        let url_counts: (i64, i64, i64, i64, String) = db
            .conn
            .query_row(
                "SELECT COUNT(*), visit_count, typed_count, last_visit, title FROM urls WHERE profile = 'work'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .unwrap();
        let visit_count: i64 = db.conn.query_row("SELECT COUNT(*) FROM visits WHERE profile = 'work'", [], |row| row.get(0)).unwrap();
        assert_eq!(url_counts, (1, 4, 2, 20, "Saved title".into()));
        assert_eq!(visit_count, 3);
        drop(db);
        remove_db(&path);
    }

    #[test]
    fn opening_database_prunes_visits_older_than_ninety_days() {
        let path = temp_path("prune");
        let mut db = Database::open(&path).unwrap();
        let now = now_ms();
        db.visit("", "https://old.example/", "Old", now - 91 * DAY_MS, false).unwrap();
        db.visit("", "https://new.example/", "New", now, false).unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        let page = db.list("", "", None, 10).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].url, "https://new.example/");
        drop(db);
        remove_db(&path);
    }
}
