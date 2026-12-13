//! Settings → Problems: this repository's GitHub issues, and creating a new one.
//!
//! The list is fetched on demand (the first time the section is shown, and when
//! Refresh is clicked), never on a timer. Both tabs share the same cache, so
//! switching between Open and Closed does not contact GitHub again. Requests
//! go through the proxy chosen in Settings → Network and use the same GitHub
//! client as the update checker.
//!
//! Creating an issue goes through a small relay (for example a Cloudflare
//! Worker) that is installed as a GitHub App scoped to Issues: Read & Write:
//! an unauthenticated client cannot POST to GitHub, and a token must never ship
//! inside the desktop binary. The relay signs a short-lived JWT with the App's
//! private key, exchanges it for a one-hour installation token per submission
//! and discards it, so there is no long-lived PAT to rotate. The relay's address
//! is read from `WHATRUST_ISSUE_RELAY` (or baked in at build time with the same
//! environment variable) and only receives the title, body and label names the
//! user typed.
//!
//! Reading is done directly against GitHub: the full issue body and its comment
//! thread are fetched on demand when a list entry is opened, and the page keeps
//! them in memory for the session (see `settings-ui/main.js`).

use crate::i18n::{tr, trf};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

const PAGE_LEN: u32 = 100;
const RELAY_ENV: &str = "WHATRUST_ISSUE_RELAY";
const TITLE_LIMIT: usize = 256;
const BODY_LIMIT: usize = 64 * 1024;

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
        format!(
            "https://api.github.com/repos/{repo}/issues/{number}/comments?per_page={PAGE_LEN}"
        ),
    )
}

#[derive(Default)]
struct Cache {
    open: Option<Vec<Issue>>,
    closed: Option<Vec<Issue>>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache::default()))
}

fn cached(state: &str) -> Option<Vec<Issue>> {
    let c = crate::lock::guard(cache());
    match state {
        "open" => c.open.clone(),
        "closed" => c.closed.clone(),
        _ => None,
    }
}

fn store(state: &str, items: Vec<Issue>) {
    let mut c = crate::lock::guard(cache());
    match state {
        "open" => c.open = Some(items),
        "closed" => c.closed = Some(items),
        _ => {}
    }
}

fn clear(state: &str) {
    let mut c = crate::lock::guard(cache());
    match state {
        "open" => c.open = None,
        "closed" => c.closed = None,
        _ => {}
    }
}

/// Put a just-created issue at the top of an already-loaded Open list. A tab
/// that has not been fetched yet stays unloaded; the next call gets the full
/// list (including this issue) from GitHub instead of showing only this one.
fn remember(issue: Issue) {
    let mut c = crate::lock::guard(cache());
    if let Some(items) = c.open.as_mut() {
        items.retain(|i| i.number != issue.number);
        items.insert(0, issue);
    }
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

/// Issues for one tab. `refresh` bypasses the cache; a failed refresh leaves no
/// stale copy behind, so the next call tries GitHub again.
pub fn list(app: &tauri::AppHandle, state: &str, refresh: bool) -> Result<Vec<Issue>, String> {
    if state != "open" && state != "closed" {
        return Err("invalid issue state".into());
    }
    if !refresh {
        if let Some(items) = cached(state) {
            return Ok(items);
        }
    } else {
        clear(state);
    }
    let net = crate::updater::Net::from_settings(&crate::settings::load(app)).map_err(|e| e.msg)?;
    let text = crate::updater::fetch_text(&net, &endpoint(state)).map_err(|e| e.msg)?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| trf("Resposta inesperada do GitHub: {0}", &[&e]))?;
    if !value.is_array() {
        return Err(tr("Não foi possível carregar as issues.").into_owned());
    }
    let items = parse_issues(&value);
    store(state, items.clone());
    Ok(items)
}

/// Full issue body and comment thread, read directly from GitHub. The page
/// caches the result for the session; a manual Refresh clears that copy, so
/// this always performs fresh requests when called.
pub fn details(app: &tauri::AppHandle, number: u64) -> Result<IssueDetail, String> {
    if number == 0 {
        return Err(tr("Número de issue inválido.").into_owned());
    }
    let (issue_url, comments_url) = detail_endpoints(number);
    let net = crate::updater::Net::from_settings(&crate::settings::load(app)).map_err(|e| e.msg)?;
    let issue_text = crate::updater::fetch_text(&net, &issue_url).map_err(|e| e.msg)?;
    let issue: Value = serde_json::from_str(&issue_text)
        .map_err(|e| trf("Resposta inesperada do GitHub: {0}", &[&e]))?;
    let comments_text = crate::updater::fetch_text(&net, &comments_url).map_err(|e| e.msg)?;
    let comments: Value = serde_json::from_str(&comments_text)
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
