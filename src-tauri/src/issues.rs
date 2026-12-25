//! Settings → Problems: this repository's GitHub issues, and creating a new one.
//!
//! Reads prefer the CDN snapshot published by `.github/workflows/sync-issues.yml`
//! to the orphan `issues-data` branch. The workflow uses the built-in
//! `GITHUB_TOKEN`, so it is not subject to the unauthenticated 60 requests/hour
//! per-IP quota; every issue body and comment thread arrives in a single JSON
//! document served by GitHub's CDN. The snapshot is cached in memory with an
//! ETag and a short TTL, so opening the section, switching tabs and opening
//! threads spend at most one request (see [`SNAPSHOT_TTL`]).
//!
//! Direct GitHub API requests remain as an automatic fallback when the CDN
//! snapshot is missing, stale or unreachable. They keep the rate-limit handling
//! from #213 and go through the proxy chosen in Settings → Network.
//!
//! Creating an issue goes through a small relay (for example a Cloudflare
//! Worker) that is installed as a GitHub App scoped to Issues: Read & Write:
//! an unauthenticated client cannot POST to GitHub, and a token must never ship
//! inside the desktop binary. The relay signs a short-lived JWT with the App's
//! private key, exchanges it for a one-hour installation token per submission
//! and discards it, so there is no long-lived PAT to rotate. The relay's address
//! is read from `WHATRUST_ISSUE_RELAY` (or baked in at build time with the same
//! environment variable) and only receives the title, body and label names the
//! user typed. A just-created issue is injected into the local caches so it is
//! visible immediately, while the workflow catches up a few seconds later.

use crate::i18n::{tr, trf};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PAGE_LEN: u32 = 100;
const RELAY_ENV: &str = "WHATRUST_ISSUE_RELAY";
const TITLE_LIMIT: usize = 256;
const BODY_LIMIT: usize = 64 * 1024;

/// A tab's list is reused for this long, so opening Settings → Problems,
/// switching tabs and coming back does not spend the 60 requests/hour budget.
const CACHE_TTL: Duration = Duration::from_secs(120);

/// The CDN snapshot is reused for this long before it is requested again. The
/// workflow refreshes it on every issue/comment event, so a couple of minutes
/// is plenty for the UI while still picking up new reports quickly.
const SNAPSHOT_TTL: Duration = Duration::from_secs(120);

/// After a snapshot failure, wait this long before trying the CDN again so an
/// outage does not add a network timeout to every list/detail request.
const SNAPSHOT_RETRY: Duration = Duration::from_secs(30);

/// Prefix for the error the page turns into a countdown plus a GitHub link.
/// The value after it is the Unix time (seconds) when the quota resets, or 0
/// when GitHub did not say.
const RATE_LIMIT_PREFIX: &str = "rate-limit:";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Label {
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub comments: u64,
    pub labels: Vec<Label>,
}

/// One reply in an issue's discussion thread.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IssueComment {
    pub id: u64,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

/// Everything the in-app detail view shows: the list fields plus the full
/// Markdown body and the chronological comment thread.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IssueDetail {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub labels: Vec<Label>,
    pub body: Option<String>,
    pub comments: Vec<IssueComment>,
}

/// A tab's list plus where it came from. `synced_at` is the workflow's
/// `updated_at` timestamp when the CDN snapshot was used, so the page can show
/// how fresh the data is without another request.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IssueList {
    pub items: Vec<Issue>,
    pub source: String,
    pub synced_at: Option<String>,
}

/// One issue from the CDN snapshot: the list fields plus the body and comments
/// that the workflow bundled into the same document.
#[derive(Clone, Debug)]
struct SnapshotIssue {
    issue: Issue,
    body: Option<String>,
    comments: Vec<IssueComment>,
}

/// The parsed `issues-snapshot.json` document.
#[derive(Clone, Debug)]
pub(crate) struct SnapshotData {
    updated_at: String,
    issues: Vec<SnapshotIssue>,
}

fn label(v: &Value) -> Option<Label> {
    Some(Label {
        name: v["name"].as_str()?.to_string(),
        color: v["color"].as_str().unwrap_or_default().to_string(),
    })
}

/// One issue from GitHub's JSON shape. Pull requests share the issues endpoint
/// but are not issues, so they are rejected here.
pub fn parse_issue(x: &Value) -> Option<Issue> {
    if x.get("pull_request").is_some() {
        return None;
    }
    Some(Issue {
        number: x["number"].as_u64()?,
        title: x["title"].as_str()?.to_string(),
        state: x["state"].as_str().unwrap_or("open").to_string(),
        url: x["html_url"].as_str()?.to_string(),
        author: x["user"]["login"].as_str().unwrap_or_default().to_string(),
        created_at: x["created_at"].as_str().unwrap_or_default().to_string(),
        updated_at: x["updated_at"].as_str().unwrap_or_default().to_string(),
        comments: x["comments"].as_u64().unwrap_or(0),
        labels: x["labels"]
            .as_array()
            .map(|a| a.iter().filter_map(label).collect())
            .unwrap_or_default(),
    })
}

/// Turn GitHub's JSON list into the fields the page shows.
pub fn parse_issues(v: &Value) -> Vec<Issue> {
    v.as_array()
        .map(|items| items.iter().filter_map(parse_issue).collect())
        .unwrap_or_default()
}

/// One comment from GitHub's JSON shape. Malformed entries are skipped so a
/// single unexpected reply cannot hide the rest of the thread.
pub fn parse_comment(x: &Value) -> Option<IssueComment> {
    Some(IssueComment {
        id: x["id"].as_u64()?,
        author: x["user"]["login"].as_str().unwrap_or_default().to_string(),
        body: x["body"].as_str().unwrap_or_default().to_string(),
        created_at: x["created_at"].as_str().unwrap_or_default().to_string(),
    })
}

pub fn parse_comments(v: &Value) -> Vec<IssueComment> {
    v.as_array()
        .map(|items| items.iter().filter_map(parse_comment).collect())
        .unwrap_or_default()
}

/// Combine the issue object and its comments array into the detail view.
pub fn parse_detail(issue: &Value, comments: &Value) -> Option<IssueDetail> {
    let parsed = parse_issue(issue)?;
    Some(IssueDetail {
        number: parsed.number,
        title: parsed.title,
        state: parsed.state,
        url: parsed.url,
        author: parsed.author,
        created_at: parsed.created_at,
        updated_at: parsed.updated_at,
        labels: parsed.labels,
        body: issue["body"].as_str().map(str::to_string),
        comments: parse_comments(comments),
    })
}

/// Parse the workflow's `issues-snapshot.json`. Each entry keeps GitHub's issue
/// shape (so [`parse_issue`] still filters pull requests) plus the full body and
/// a `comments_data` array bundled by the Action. A malformed entry is skipped
/// instead of hiding the rest of the snapshot.
pub fn parse_snapshot(v: &Value) -> Option<SnapshotData> {
    let items = v["issues"].as_array()?;
    let mut issues = Vec::with_capacity(items.len());
    for item in items {
        let Some(issue) = parse_issue(item) else {
            continue;
        };
        let comments = item
            .get("comments_data")
            .or_else(|| item.get("comments").filter(|c| c.is_array()))
            .map(parse_comments)
            .unwrap_or_default();
        issues.push(SnapshotIssue {
            issue,
            body: item["body"].as_str().map(str::to_string),
            comments,
        });
    }
    Some(SnapshotData {
        updated_at: v["updated_at"].as_str().unwrap_or_default().to_string(),
        issues,
    })
}

fn detail_from_snapshot(item: &SnapshotIssue) -> IssueDetail {
    let issue = &item.issue;
    IssueDetail {
        number: issue.number,
        title: issue.title.clone(),
        state: issue.state.clone(),
        url: issue.url.clone(),
        author: issue.author.clone(),
        created_at: issue.created_at.clone(),
        updated_at: issue.updated_at.clone(),
        labels: issue.labels.clone(),
        body: item.body.clone(),
        comments: item.comments.clone(),
    }
}

/// The snapshot is published to an orphan branch and served by GitHub's CDN,
/// so it does not count against the API quota. Explicit refreshes append a
/// cache-busting timestamp because GitHub's CDN caches files for ~5 minutes,
/// which would otherwise hide a just-published issue/comment.
fn snapshot_url(bust: bool) -> String {
    let base = format!(
        "https://raw.githubusercontent.com/{}/issues-data/issues-snapshot.json",
        crate::updater::REPO
    );
    if !bust {
        return base;
    }
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{base}?t={millis}")
}

fn endpoint(state: &str) -> String {
    format!(
        "https://api.github.com/repos/{}/issues?state={state}&per_page={PAGE_LEN}&sort=updated&direction=desc",
        crate::updater::REPO
    )
}

fn detail_endpoints(number: u64) -> (String, String) {
    let repo = crate::updater::REPO;
    (
        format!("https://api.github.com/repos/{repo}/issues/{number}"),
        format!("https://api.github.com/repos/{repo}/issues/{number}/comments?per_page={PAGE_LEN}"),
    )
}

#[derive(Clone)]
struct CachedList {
    items: Vec<Issue>,
    fetched: Instant,
    etag: Option<String>,
    source: String,
    synced_at: Option<String>,
}

#[derive(Default)]
struct Cache {
    open: Option<CachedList>,
    closed: Option<CachedList>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache::default()))
}

fn entry(state: &str) -> Option<CachedList> {
    let c = crate::lock::guard(cache());
    match state {
        "open" => c.open.clone(),
        "closed" => c.closed.clone(),
        _ => None,
    }
}

fn store(
    state: &str,
    items: Vec<Issue>,
    etag: Option<String>,
    source: &str,
    synced_at: Option<String>,
) {
    let mut c = crate::lock::guard(cache());
    let entry = CachedList {
        items,
        fetched: Instant::now(),
        etag,
        source: source.to_string(),
        synced_at,
    };
    match state {
        "open" => c.open = Some(entry),
        "closed" => c.closed = Some(entry),
        _ => {}
    }
}

#[derive(Clone)]
struct CachedSnapshot {
    data: SnapshotData,
    fetched: Instant,
    etag: Option<String>,
}

#[derive(Default)]
struct SnapshotCache {
    current: Option<CachedSnapshot>,
    failed_at: Option<Instant>,
}

fn snapshot_cache() -> &'static Mutex<SnapshotCache> {
    static S: OnceLock<Mutex<SnapshotCache>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(SnapshotCache::default()))
}

fn snapshot_cached() -> Option<CachedSnapshot> {
    crate::lock::guard(snapshot_cache()).current.clone()
}

fn store_snapshot(data: SnapshotData, etag: Option<String>) {
    let mut cache = crate::lock::guard(snapshot_cache());
    let etag = etag.or_else(|| cache.current.as_ref().and_then(|c| c.etag.clone()));
    cache.current = Some(CachedSnapshot {
        data,
        fetched: Instant::now(),
        etag,
    });
    cache.failed_at = None;
}

fn mark_snapshot_failed() {
    crate::lock::guard(snapshot_cache()).failed_at = Some(Instant::now());
}

/// Drop every cached issue list and the full snapshot (bodies and comment
/// threads) when the Problems section is left. The next Refresh fetches fresh
/// data instead of keeping issue content resident in memory.
pub fn clear_cache() {
    {
        let mut c = crate::lock::guard(cache());
        c.open = None;
        c.closed = None;
    }
    let mut s = crate::lock::guard(snapshot_cache());
    s.current = None;
    s.failed_at = None;
}

/// A snapshot outage must not add a timeout to every subsequent request, but an
/// explicit Refresh (or a short wait) tries the CDN again.
fn snapshot_may_retry() -> bool {
    match crate::lock::guard(snapshot_cache()).failed_at {
        Some(at) => at.elapsed() >= SNAPSHOT_RETRY,
        None => true,
    }
}

/// Fetch and parse the CDN snapshot. `refresh` bypasses the memory TTL and asks
/// conditionally with the previous ETag; an unchanged document comes back as a
/// free `304 Not Modified`.
fn snapshot_data(net: &crate::updater::Net, refresh: bool) -> Result<SnapshotData, String> {
    let cached = snapshot_cached();
    if !refresh {
        if let Some(c) = &cached {
            if c.fetched.elapsed() <= SNAPSHOT_TTL {
                return Ok(c.data.clone());
            }
        }
        if !snapshot_may_retry() {
            return Err("snapshot temporarily unavailable".into());
        }
    }
    let etag = cached.as_ref().and_then(|c| c.etag.clone());
    let response = match github_get(net, &snapshot_url(refresh), etag.as_deref()) {
        Ok(response) => response,
        Err(e) => {
            mark_snapshot_failed();
            return Err(e);
        }
    };
    // 404 means the issues-data branch has not been seeded yet (fresh fork or
    // first run). Treat it as uninitialized and fall back silently.
    if response.status == 404 {
        mark_snapshot_failed();
        return Err("snapshot not initialized".into());
    }
    if response.status == 304 {
        let cached = cached.ok_or_else(|| "snapshot not modified without a copy".to_string())?;
        let data = cached.data.clone();
        store_snapshot(data.clone(), response.etag.or(cached.etag));
        return Ok(data);
    }
    if response.status != 200 {
        mark_snapshot_failed();
        return Err(trf(
            "Não foi possível carregar o snapshot das issues (HTTP {0}).",
            &[&response.status],
        ));
    }
    let value: Value = match serde_json::from_str(&response.body) {
        Ok(value) => value,
        Err(e) => {
            mark_snapshot_failed();
            return Err(trf(
                "Resposta inesperada do snapshot das issues: {0}",
                &[&e],
            ));
        }
    };
    let data = match parse_snapshot(&value) {
        Some(data) => data,
        None => {
            mark_snapshot_failed();
            return Err(tr("Não foi possível carregar o snapshot das issues.").into_owned());
        }
    };
    store_snapshot(data.clone(), response.etag);
    Ok(data)
}

/// Put a just-created issue at the top of an already-loaded Open list, and into
/// the snapshot copy when it is already in memory. A tab that has not been
/// fetched yet stays unloaded; the next call gets the full list from the CDN.
fn remember(issue: Issue) {
    {
        let mut c = crate::lock::guard(cache());
        if let Some(entry) = c.open.as_mut() {
            entry.items.retain(|i| i.number != issue.number);
            entry.items.insert(0, issue.clone());
            entry.fetched = Instant::now();
        }
    }
    // Keep the optimistic issue visible when the list is rebuilt from the
    // snapshot before the workflow has had time to publish it.
    let mut cache = crate::lock::guard(snapshot_cache());
    if let Some(snapshot) = cache.current.as_mut() {
        if let Some(existing) = snapshot
            .data
            .issues
            .iter_mut()
            .find(|i| i.issue.number == issue.number)
        {
            existing.issue = issue;
        } else {
            snapshot.data.issues.insert(
                0,
                SnapshotIssue {
                    issue,
                    body: None,
                    comments: Vec::new(),
                },
            );
        }
    }
}

/// The status, rate-limit headers and body of one GitHub response.
struct GitHubResponse {
    status: u16,
    body: String,
    etag: Option<String>,
    remaining: Option<u64>,
    reset: Option<i64>,
    retry_after: Option<i64>,
}

fn header(headers: &ureq::http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn header_number<T: std::str::FromStr>(headers: &ureq::http::HeaderMap, name: &str) -> Option<T> {
    header(headers, name)?.trim().parse().ok()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Fetch a GitHub URL with the configured proxy. `etag` makes the request
/// conditional; a `304 Not Modified` means the cached copy is still current
/// and, importantly, is not charged to the unauthenticated quota.
fn github_get(
    net: &crate::updater::Net,
    url: &str,
    etag: Option<&str>,
) -> Result<GitHubResponse, String> {
    let agent = net
        .agent_allow_errors(Duration::from_secs(60))
        .map_err(|e| e.msg)?;
    let mut request = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(tag) = etag.filter(|t| !t.is_empty()) {
        request = request.header("If-None-Match", tag);
    }
    let mut response = request
        .call()
        .map_err(|e| trf("Falha de rede: {0}", &[&e]))?;
    let status = response.status().as_u16();
    let headers = response.headers();
    let etag = header(headers, "etag");
    let remaining = header_number(headers, "x-ratelimit-remaining");
    let reset = header_number(headers, "x-ratelimit-reset");
    let retry_after = header_number(headers, "retry-after");
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| trf("Falha de rede: {0}", &[&e]))?;
    Ok(GitHubResponse {
        status,
        body,
        etag,
        remaining,
        reset,
        retry_after,
    })
}

/// When this response means the per-IP quota is gone, the Unix time it resets.
/// GitHub answers `403` with `X-RateLimit-Remaining: 0`, or `429`, and may add
/// `Retry-After` for a secondary limit whose reset header is absent.
fn rate_limit_reset(response: &GitHubResponse) -> Option<i64> {
    if response.status != 403 && response.status != 429 {
        return None;
    }
    let limited =
        response.status == 429 || response.remaining == Some(0) || response.retry_after.is_some();
    if !limited {
        return None;
    }
    Some(match (response.reset, response.retry_after) {
        (Some(reset), _) if reset > 0 => reset,
        (_, Some(seconds)) if seconds > 0 => unix_now() + seconds,
        _ => 0,
    })
}

fn rate_limit_error(reset: i64) -> String {
    format!("{RATE_LIMIT_PREFIX}{reset}")
}

/// The relay endpoint configured for this build or process. Empty means the
/// feature is not deployed, which is reported to the user instead of silently
/// sending their text somewhere else.
fn relay_url() -> Result<String, String> {
    let raw = std::env::var(RELAY_ENV)
        .ok()
        .or_else(|| option_env!("WHATRUST_ISSUE_RELAY").map(str::to_string))
        .unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(tr("O envio de issues não está configurado.").into_owned());
    }
    let url = tauri::Url::parse(raw).map_err(|e| trf("Endereço do relay inválido: {0}", &[&e]))?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err(tr("O relay de issues precisa usar HTTPS.").into_owned());
    }
    Ok(raw.trim_end_matches('/').to_string())
}

/// Validate the form and turn it into the relay's JSON body.
pub fn issue_payload(title: &str, body: &str, labels: &str) -> Result<Value, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err(tr("O título da issue não pode ficar vazio.").into_owned());
    }
    if title.chars().count() > TITLE_LIMIT {
        return Err(trf(
            "O título da issue pode ter no máximo {0} caracteres.",
            &[&TITLE_LIMIT],
        ));
    }
    let body = body.trim();
    if body.chars().count() > BODY_LIMIT {
        return Err(trf(
            "A descrição da issue pode ter no máximo {0} caracteres.",
            &[&BODY_LIMIT],
        ));
    }
    let labels: Vec<String> = labels
        .split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    Ok(json!({ "title": title, "body": body, "labels": labels }))
}

/// Accept both the bare GitHub issue object and a relay that wraps it in
/// `{ "issue": ... }` (or `{ "data": ... }`).
pub fn parse_created(v: &Value) -> Option<Issue> {
    parse_issue(v)
        .or_else(|| parse_issue(&v["issue"]))
        .or_else(|| parse_issue(&v["data"]))
}

fn submit(net: &crate::updater::Net, relay: &str, payload: &Value) -> Result<Issue, String> {
    let text = crate::updater::post_json(net, relay, payload).map_err(|e| e.msg)?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| trf("Resposta inesperada do relay: {0}", &[&e]))?;
    parse_created(&value).ok_or_else(|| tr("O relay não devolveu a issue criada.").into_owned())
}

/// Create an issue through the configured relay and update the Open cache.
pub fn create(
    app: &tauri::AppHandle,
    title: &str,
    body: &str,
    labels: &str,
) -> Result<Issue, String> {
    let payload = issue_payload(title, body, labels)?;
    let relay = relay_url()?;
    let net = crate::updater::Net::from_settings(&crate::settings::load(app)).map_err(|e| e.msg)?;
    let issue = submit(&net, &relay, &payload)?;
    remember(issue.clone());
    Ok(issue)
}

/// Issues for one tab. The CDN snapshot is preferred; when it is unavailable
/// the direct GitHub API is used instead. `refresh` bypasses both memory caches
/// and asks conditionally with the previous ETag, so an unchanged document comes
/// back as a free `304`. A failed refresh leaves the cached copy intact until
/// the next attempt.
pub fn list(app: &tauri::AppHandle, state: &str, refresh: bool) -> Result<IssueList, String> {
    if state != "open" && state != "closed" {
        return Err("invalid issue state".into());
    }
    if !refresh {
        if let Some(entry) = entry(state) {
            if entry.fetched.elapsed() <= CACHE_TTL {
                return Ok(IssueList {
                    items: entry.items,
                    source: entry.source,
                    synced_at: entry.synced_at,
                });
            }
        }
    }
    let net = crate::updater::Net::from_settings(&crate::settings::load(app)).map_err(|e| e.msg)?;

    // Preferred path: one CDN document holds every open/closed issue, its body
    // and its comments, so neither the list nor the detail view spends API quota.
    if let Ok(snapshot) = snapshot_data(&net, refresh) {
        let items: Vec<Issue> = snapshot
            .issues
            .iter()
            .filter(|item| item.issue.state == state)
            .map(|item| item.issue.clone())
            .collect();
        store(
            state,
            items.clone(),
            None,
            "snapshot",
            Some(snapshot.updated_at.clone()),
        );
        return Ok(IssueList {
            items,
            source: "snapshot".into(),
            synced_at: Some(snapshot.updated_at),
        });
    }

    // Fallback: the direct GitHub API with the rate-limit handling from #213.
    // Keep the old entry for a conditional request and for the 304 body.
    let previous = entry(state);
    let etag = if refresh {
        previous.as_ref().and_then(|e| e.etag.clone())
    } else {
        None
    };
    let response = github_get(&net, &endpoint(state), etag.as_deref())?;
    if let Some(reset) = rate_limit_reset(&response) {
        return Err(rate_limit_error(reset));
    }
    if response.status == 304 {
        let previous =
            previous.ok_or_else(|| tr("Não foi possível carregar as issues.").into_owned())?;
        store(
            state,
            previous.items.clone(),
            response.etag.or(previous.etag),
            &previous.source,
            previous.synced_at.clone(),
        );
        return Ok(IssueList {
            items: previous.items,
            source: "cache".into(),
            synced_at: previous.synced_at,
        });
    }
    if response.status != 200 {
        return Err(trf(
            "Não foi possível carregar as issues (HTTP {0}).",
            &[&response.status],
        ));
    }
    let value: Value = serde_json::from_str(&response.body)
        .map_err(|e| trf("Resposta inesperada do GitHub: {0}", &[&e]))?;
    if !value.is_array() {
        return Err(tr("Não foi possível carregar as issues.").into_owned());
    }
    let items = parse_issues(&value);
    store(state, items.clone(), response.etag, "github", None);
    Ok(IssueList {
        items,
        source: "github".into(),
        synced_at: None,
    })
}

/// Full issue body and comment thread. The CDN snapshot already carries every
/// thread, so opening an issue normally costs no request at all; only when the
/// snapshot is unavailable does this fall back to two direct GitHub requests.
pub fn details(app: &tauri::AppHandle, number: u64) -> Result<IssueDetail, String> {
    if number == 0 {
        return Err(tr("Número de issue inválido.").into_owned());
    }
    let net = crate::updater::Net::from_settings(&crate::settings::load(app)).map_err(|e| e.msg)?;

    if let Ok(snapshot) = snapshot_data(&net, false) {
        if let Some(item) = snapshot
            .issues
            .iter()
            .find(|item| item.issue.number == number)
        {
            return Ok(detail_from_snapshot(item));
        }
    }

    let (issue_url, comments_url) = detail_endpoints(number);
    let issue_response = github_get(&net, &issue_url, None)?;
    if let Some(reset) = rate_limit_reset(&issue_response) {
        return Err(rate_limit_error(reset));
    }
    if issue_response.status != 200 {
        return Err(trf(
            "Não foi possível carregar a issue (HTTP {0}).",
            &[&issue_response.status],
        ));
    }
    let issue: Value = serde_json::from_str(&issue_response.body)
        .map_err(|e| trf("Resposta inesperada do GitHub: {0}", &[&e]))?;

    let comments_response = github_get(&net, &comments_url, None)?;
    if let Some(reset) = rate_limit_reset(&comments_response) {
        return Err(rate_limit_error(reset));
    }
    if comments_response.status != 200 {
        return Err(trf(
            "Não foi possível carregar a issue (HTTP {0}).",
            &[&comments_response.status],
        ));
    }
    let comments: Value = serde_json::from_str(&comments_response.body)
        .map_err(|e| trf("Resposta inesperada do GitHub: {0}", &[&e]))?;
    if !comments.is_array() {
        return Err(tr("Não foi possível carregar a issue.").into_owned());
    }
    parse_detail(&issue, &comments)
        .ok_or_else(|| tr("Não foi possível carregar a issue.").into_owned())
}

pub fn issue_url(number: u64) -> Result<tauri::Url, String> {
    if number == 0 {
        return Err("invalid issue".into());
    }
    tauri::Url::parse(&format!(
        "https://github.com/{}/issues/{number}",
        crate::updater::REPO
    ))
    .map_err(|e| e.to_string())
}

/// The repository's issue list on github.com, for the rate-limit fallback.
pub fn issues_url() -> Result<tauri::Url, String> {
    tauri::Url::parse(&format!(
        "https://github.com/{}/issues",
        crate::updater::REPO
    ))
    .map_err(|e| e.to_string())
}

pub fn new_issue_url(title: &str, body: &str, labels: &str) -> Result<tauri::Url, String> {
    let mut url = tauri::Url::parse(&format!(
        "https://github.com/{}/issues/new",
        crate::updater::REPO
    ))
    .map_err(|e| e.to_string())?;
    let mut query = url.query_pairs_mut();
    if !title.trim().is_empty() {
        query.append_pair("title", title.trim());
    }
    if !body.trim().is_empty() {
        query.append_pair("body", body.trim());
    }
    if !labels.trim().is_empty() {
        query.append_pair("labels", labels.trim());
    }
    drop(query);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fake_relay(body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            let head_end = loop {
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break 0;
                }
                buf.extend_from_slice(&chunk[..n]);
            };
            let headers = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
            let len = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while buf.len() < head_end + len {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            tx.send(String::from_utf8_lossy(&buf).to_string()).unwrap();
            let response = format!(
                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        });
        (format!("http://{addr}/issues"), rx)
    }

    #[test]
    fn parse_keeps_issues_and_drops_pull_requests() {
        let value = json!([
            {
                "number": 142,
                "title": "Feature",
                "state": "open",
                "html_url": "https://github.com/karem505/whatRust/issues/142",
                "user": { "login": "someone" },
                "created_at": "2026-11-28T03:27:49Z",
                "updated_at": "2026-11-28T06:43:27Z",
                "comments": 3,
                "labels": [{ "name": "enhancement", "color": "a2eeef" }]
            },
            {
                "number": 49,
                "title": "A pull request",
                "state": "closed",
                "html_url": "https://github.com/karem505/whatRust/pull/49",
                "user": { "login": "someone" },
                "pull_request": { "url": "https://api.github.com/repos/x/y/pulls/49" },
                "labels": []
            }
        ]);
        let issues = parse_issues(&value);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 142);
        assert_eq!(issues[0].author, "someone");
        assert_eq!(issues[0].comments, 3);
        assert_eq!(issues[0].labels[0].name, "enhancement");
    }

    #[test]
    fn parse_tolerates_a_malformed_item_and_missing_optional_fields() {
        let value = json!([
            { "title": "no number" },
            { "number": 7, "title": "still shown", "html_url": "https://example/7" }
        ]);
        let issues = parse_issues(&value);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 7);
        assert_eq!(issues[0].state, "open");
        assert_eq!(issues[0].comments, 0);
        assert!(issues[0].labels.is_empty());
    }

    #[test]
    fn new_issue_url_only_targets_this_repository_and_encodes_fields() {
        let url =
            new_issue_url("A title & more", "line one\nline two", "bug, help wanted").unwrap();
        assert_eq!(url.host_str(), Some("github.com"));
        assert!(url.path().ends_with("/whatRust/issues/new"));
        let pairs: Vec<_> = url.query_pairs().collect();
        assert!(pairs.contains(&("title".into(), "A title & more".into())));
        assert!(pairs.contains(&("body".into(), "line one\nline two".into())));
        assert!(pairs.contains(&("labels".into(), "bug, help wanted".into())));
    }

    #[test]
    fn issue_url_rejects_zero() {
        assert!(issue_url(0).is_err());
        assert_eq!(
            issue_url(142).unwrap().as_str(),
            "https://github.com/karem505/whatRust/issues/142"
        );
    }

    #[test]
    fn payload_trims_fields_and_splits_labels() {
        let body = issue_payload("  A title  ", "  body\n", "bug, , help wanted ").unwrap();
        assert_eq!(body["title"], "A title");
        assert_eq!(body["body"], "body");
        assert_eq!(body["labels"], json!(["bug", "help wanted"]));
    }

    #[test]
    fn payload_requires_a_title_and_enforces_limits() {
        assert!(issue_payload("   ", "", "").is_err());
        assert!(issue_payload(&"x".repeat(TITLE_LIMIT + 1), "", "").is_err());
        assert!(issue_payload("ok", &"x".repeat(BODY_LIMIT + 1), "").is_err());
    }

    #[test]
    fn a_created_issue_may_be_wrapped_by_the_relay() {
        let issue = json!({
            "number": 170,
            "title": "In-app issue",
            "state": "open",
            "html_url": "https://github.com/karem505/whatRust/issues/170",
            "user": { "login": "someone" },
            "labels": []
        });
        assert_eq!(parse_created(&issue).unwrap().number, 170);
        assert_eq!(
            parse_created(&json!({ "issue": issue })).unwrap().number,
            170
        );
        assert!(parse_created(&json!({ "message": "denied" })).is_none());
    }

    #[test]
    fn parse_detail_keeps_the_body_and_the_comment_thread() {
        let issue = json!({
            "number": 198,
            "title": "In-app issue details",
            "state": "open",
            "html_url": "https://github.com/karem505/whatRust/issues/198",
            "user": { "login": "author" },
            "created_at": "2026-12-13T05:55:17Z",
            "updated_at": "2026-12-13T06:00:00Z",
            "body": "# Bug\n\nSteps to reproduce.",
            "labels": [{ "name": "enhancement", "color": "a2eeef" }]
        });
        let comments = json!([
            {
                "id": 10,
                "user": { "login": "maintainer" },
                "body": "A workaround is available.",
                "created_at": "2026-12-13T06:10:00Z"
            },
            { "id": "not a number" }
        ]);
        let detail = parse_detail(&issue, &comments).unwrap();
        assert_eq!(detail.number, 198);
        assert_eq!(detail.body.as_deref(), Some("# Bug\n\nSteps to reproduce."));
        assert_eq!(detail.labels[0].name, "enhancement");
        assert_eq!(detail.comments.len(), 1);
        assert_eq!(detail.comments[0].id, 10);
        assert_eq!(detail.comments[0].author, "maintainer");
        assert_eq!(detail.comments[0].body, "A workaround is available.");
    }

    #[test]
    fn parse_detail_rejects_pull_requests_and_allows_a_missing_body() {
        let pr = json!({
            "number": 49,
            "title": "A pull request",
            "html_url": "https://github.com/karem505/whatRust/pull/49",
            "pull_request": { "url": "https://api.github.com/repos/x/y/pulls/49" }
        });
        assert!(parse_detail(&pr, &json!([])).is_none());

        let issue = json!({
            "number": 7,
            "title": "No body",
            "html_url": "https://github.com/karem505/whatRust/issues/7",
            "body": null
        });
        let detail = parse_detail(&issue, &json!({ "message": "rate limited" })).unwrap();
        assert_eq!(detail.body, None);
        assert!(detail.comments.is_empty());
    }

    #[test]
    fn parse_snapshot_serves_list_and_thread_details_from_one_document() {
        let snapshot = json!({
            "repo": "karem505/whatRust",
            "updated_at": "2026-12-16T12:34:56Z",
            "issues": [
                {
                    "number": 217,
                    "title": "CDN snapshot",
                    "state": "open",
                    "html_url": "https://github.com/karem505/whatRust/issues/217",
                    "user": { "login": "maintainer" },
                    "created_at": "2026-12-15T10:00:00Z",
                    "updated_at": "2026-12-16T12:00:00Z",
                    "comments": 1,
                    "labels": [{ "name": "enhancement", "color": "a2eeef" }],
                    "body": "Reads from the CDN.",
                    "comments_data": [
                        {
                            "id": 9,
                            "user": { "login": "someone" },
                            "body": "Looks good.",
                            "created_at": "2026-12-16T11:00:00Z"
                        }
                    ]
                },
                {
                    "number": 49,
                    "title": "A pull request",
                    "state": "closed",
                    "html_url": "https://github.com/karem505/whatRust/pull/49",
                    "pull_request": { "url": "https://api.github.com/repos/x/y/pulls/49" }
                }
            ]
        });
        let parsed = parse_snapshot(&snapshot).unwrap();
        assert_eq!(parsed.updated_at, "2026-12-16T12:34:56Z");
        assert_eq!(parsed.issues.len(), 1);
        assert_eq!(parsed.issues[0].issue.number, 217);
        assert_eq!(parsed.issues[0].issue.comments, 1);
        assert_eq!(
            parsed.issues[0].body.as_deref(),
            Some("Reads from the CDN.")
        );
        let detail = detail_from_snapshot(&parsed.issues[0]);
        assert_eq!(detail.number, 217);
        assert_eq!(detail.comments.len(), 1);
        assert_eq!(detail.comments[0].author, "someone");
        assert_eq!(detail.comments[0].body, "Looks good.");
    }

    #[test]
    fn snapshot_url_cache_busts_only_on_manual_refresh() {
        let plain = snapshot_url(false);
        assert!(plain.ends_with("/issues-data/issues-snapshot.json"));
        assert!(!plain.contains("?t="));
        let busted = snapshot_url(true);
        assert!(busted.contains("/issues-data/issues-snapshot.json?t="));
    }

    #[test]
    fn parse_snapshot_accepts_the_slim_workflow_projection() {
        let snapshot = json!({
            "repo": "karem505/whatRust",
            "updated_at": "2026-12-16T12:34:56Z",
            "issues": [
                {
                    "number": 218,
                    "title": "Harden snapshot",
                    "body": "Slim projection.",
                    "state": "open",
                    "html_url": "https://github.com/karem505/whatRust/issues/218",
                    "created_at": "2026-12-16T10:00:00Z",
                    "updated_at": "2026-12-16T12:00:00Z",
                    "comments": 1,
                    "labels": [{ "name": "enhancement", "color": "a2eeef" }],
                    "user": { "login": "maintainer" },
                    "comments_data": [
                        {
                            "id": 11,
                            "body": "Nice.",
                            "created_at": "2026-12-16T11:00:00Z",
                            "user": { "login": "someone" }
                        }
                    ]
                }
            ]
        });
        let parsed = parse_snapshot(&snapshot).unwrap();
        assert_eq!(parsed.issues.len(), 1);
        assert_eq!(parsed.issues[0].issue.author, "maintainer");
        assert_eq!(parsed.issues[0].comments.len(), 1);
        assert_eq!(parsed.issues[0].comments[0].id, 11);
    }

    #[test]
    fn parse_snapshot_rejects_a_document_without_an_issues_array() {
        assert!(parse_snapshot(&json!({ "updated_at": "x" })).is_none());
    }

    #[test]
    fn parse_comments_skips_entries_without_an_id() {
        let comments = json!([
            { "body": "no id" },
            { "id": 1, "body": "kept", "user": { "login": "someone" } }
        ]);
        let parsed = parse_comments(&comments);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, 1);
        assert_eq!(parsed[0].author, "someone");
        assert_eq!(parsed[0].created_at, "");
    }

    #[test]
    fn submit_posts_json_to_the_relay_and_reads_the_created_issue() {
        let (url, request) = fake_relay(
            r#"{"number":171,"title":"New issue","state":"open","html_url":"https://github.com/karem505/whatRust/issues/171","user":{"login":"relay"},"labels":[{"name":"enhancement","color":"a2eeef"}]}"#,
        );
        let payload = issue_payload("New issue", "Some detail", "enhancement").unwrap();
        let issue = submit(&crate::updater::Net::default(), &url, &payload).unwrap();
        assert_eq!(issue.number, 171);
        assert_eq!(issue.author, "relay");
        assert_eq!(issue.labels[0].name, "enhancement");

        let request = request
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("relay saw the request");
        let lower = request.to_ascii_lowercase();
        assert!(request.starts_with("POST /issues HTTP/1.1"), "{request}");
        assert!(
            lower.contains("content-type: application/json"),
            "{request}"
        );
        assert!(request.contains(r#""title":"New issue""#), "{request}");
        assert!(request.contains(r#""labels":["enhancement"]"#), "{request}");
    }
}
