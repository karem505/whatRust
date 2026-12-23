//! Settings → Problems: a read-only view of this repository's GitHub issues.
//!
//! The list is fetched on demand (the first time the section is shown, and when
//! Refresh is clicked), never on a timer. Both tabs share the same cache, so
//! switching between Open and Closed does not contact GitHub again. Requests
//! go through the proxy chosen in Settings → Network and use the same GitHub
//! client as the update checker.

use crate::i18n::{tr, trf};
use serde::Serialize;
use serde_json::Value;
use std::sync::{Mutex, OnceLock};

const PAGE_LEN: u32 = 100;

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

fn label(v: &Value) -> Option<Label> {
    Some(Label {
        name: v["name"].as_str()?.to_string(),
        color: v["color"].as_str().unwrap_or_default().to_string(),
    })
}

/// Turn GitHub's JSON list into the fields the page shows. Pull requests share
/// the issues endpoint but are not issues; the list view does not offer them.
pub fn parse_issues(v: &Value) -> Vec<Issue> {
    let Some(items) = v.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|x| x.get("pull_request").is_none())
        .filter_map(|x| {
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
        })
        .collect()
}

fn endpoint(state: &str) -> String {
    format!(
        "https://api.github.com/repos/{}/issues?state={state}&per_page={PAGE_LEN}&sort=updated&direction=desc",
        crate::updater::REPO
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
}
