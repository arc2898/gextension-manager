// SPDX-License-Identifier: GPL-3.0-or-later

//! Client for extensions.gnome.org (EGO).
//!
//! Search results are cached in memory for a short time so repeated queries
//! while typing and switching views do not hammer the public API. No host
//! filesystem access or external cache directory is needed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use chrono::Utc;
use reqwest::blocking::Client;
use serde::{Deserialize, Deserializer};

const API: &str = "https://extensions.gnome.org";
const CACHE_TTL: Duration = Duration::from_secs(300);

// Several fields are consumed by the details view added in the next milestone.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct VersionInfo {
    pub pk: u64,
    pub version: i64,
}

#[allow(dead_code)]
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// Icon, screenshot and pk are used by the upcoming details panel.
#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct RemoteExtension {
    pub uuid: String,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub creator: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub description: String,
    pub pk: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub downloads: u64,
    #[serde(default)]
    pub version: Option<i64>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub icon: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub screenshot: String,
    #[serde(default)]
    pub shell_version_map: HashMap<String, VersionInfo>,
}

impl RemoteExtension {
    /// All Shell versions for which a published version exists.
    pub fn supported_versions(&self) -> Vec<String> {
        self.shell_version_map.keys().cloned().collect()
    }

    /// Version tag of the best match for the running Shell, if any.
    #[allow(dead_code)] // consumed by the audit/rollback milestone
    pub fn version_tag_for(&self, shell_version: &str) -> Option<u64> {
        self.shell_version_map
            .get(shell_version)
            .or_else(|| {
                let major = shell_version.split('.').next().unwrap_or(shell_version);
                self.shell_version_map
                    .iter()
                    .find(|(version, _)| version.split('.').next().unwrap_or(version) == major)
                    .map(|(_, info)| info)
            })
            .map(|info| info.pk)
    }
}

#[derive(Deserialize)]
struct QueryResponse {
    #[serde(default)]
    extensions: Vec<RemoteExtension>,
}

#[derive(Clone)]
struct Cached {
    at: Instant,
    results: Vec<RemoteExtension>,
}

#[derive(Clone)]
pub struct EgoClient {
    http: Client,
    cache: RefCell<HashMap<String, Cached>>,
    info_cache: RefCell<HashMap<String, RemoteExtension>>,
}

impl EgoClient {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("gextension-manager/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("cannot create HTTP client")?;
        Ok(Self {
            http,
            cache: RefCell::new(HashMap::new()),
            info_cache: RefCell::new(HashMap::new()),
        })
    }

    /// Search the extension site, filtered for the running Shell version.
    #[allow(dead_code)] // convenience wrapper used by external tools/tests
    pub fn search(&self, query: &str, shell_version: &str) -> Result<Vec<RemoteExtension>> {
        self.search_page(query, shell_version, 1)
    }

    /// Search a specific results page (1-based) for "Load More".
    pub fn search_page(
        &self,
        query: &str,
        shell_version: &str,
        page: u32,
    ) -> Result<Vec<RemoteExtension>> {
        let mut url = reqwest::Url::parse(&format!("{API}/extension-query/"))
            .context("invalid extensions.gnome.org URL")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("search", query);
            if !shell_version.is_empty() {
                pairs.append_pair("shell_version", shell_version);
            }
            pairs.append_pair("page", &page.to_string());
        }

        let key = url.to_string();
        if let Some(cached) = self.cache.borrow().get(&key)
            && cached.at.elapsed() < CACHE_TTL
        {
            return Ok(cached.results.clone());
        }

        let response: QueryResponse = self
            .http
            .get(url.clone())
            .send()
            .with_context(|| format!("request to {key} failed"))?
            .error_for_status()
            .with_context(|| format!("extensions.gnome.org returned an error for {key}"))?
            .json()
            .context("cannot parse search results")?;

        self.cache.borrow_mut().insert(
            key,
            Cached {
                at: Instant::now(),
                results: response.extensions.clone(),
            },
        );
        Ok(response.extensions)
    }

    /// Fetch the most popular extensions for the running Shell version.
    /// Used as the "top repositories" list before the user searches.
    pub fn top(&self, shell_version: &str, limit: usize) -> Result<Vec<RemoteExtension>> {
        self.top_page(shell_version, 1, limit)
    }

    /// Fetch a page of the most popular extensions.
    pub fn top_page(
        &self,
        shell_version: &str,
        page: u32,
        limit: usize,
    ) -> Result<Vec<RemoteExtension>> {
        let mut url = reqwest::Url::parse(&format!("{API}/extension-query/"))
            .context("invalid extensions.gnome.org URL")?;
        {
            let mut pairs = url.query_pairs_mut();
            if !shell_version.is_empty() {
                pairs.append_pair("shell_version", shell_version);
            }
            pairs.append_pair("sort", "downloads");
            pairs.append_pair("page", &page.to_string());
        }
        let response: QueryResponse = self
            .http
            .get(url)
            .send()
            .context("top extensions request failed")?
            .error_for_status()
            .context("top extensions request was rejected")?
            .json()
            .context("cannot parse top extensions")?;
        Ok(response.extensions.into_iter().take(limit).collect())
    }

    /// Look up one extension by UUID for update checks.
    pub fn info(&self, uuid: &str, shell_version: &str) -> Result<RemoteExtension> {
        if let Some(cached) = self.info_cache.borrow().get(uuid) {
            return Ok(cached.clone());
        }
        let mut url = reqwest::Url::parse(&format!("{API}/extension-info/"))
            .context("invalid extensions.gnome.org URL")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("uuid", uuid);
            if !shell_version.is_empty() {
                pairs.append_pair("shell_version", shell_version);
            }
        }
        let info: RemoteExtension = self
            .http
            .get(url)
            .send()
            .context("extension info request failed")?
            .error_for_status()
            .context("extension info request was rejected")?
            .json()
            .context("cannot parse extension info")?;
        self.info_cache
            .borrow_mut()
            .insert(uuid.to_string(), info.clone());
        Ok(info)
    }

    /// Resolve an EGO asset path (icon or screenshot) to a full URL.
    pub fn asset_url(path: &str) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        if path.starts_with("https://") || path.starts_with("http://") {
            return Some(path.to_string());
        }
        if path.starts_with('/') {
            return Some(format!("{API}{path}"));
        }
        None
    }

    /// Download an extension bundle into memory for auditing.
    pub fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        Ok(self
            .http
            .get(url)
            .send()
            .with_context(|| format!("download of {url} failed"))?
            .error_for_status()
            .with_context(|| format!("download of {url} was rejected"))?
            .bytes()
            .context("cannot read downloaded bundle")?
            .to_vec())
    }

    /// Days since the upstream GitHub repository was last pushed, when the
    /// extension declares a GitHub source URL. Returns None otherwise.
    pub fn last_activity_days(&self, url: &str) -> Option<i64> {
        let (owner, repo) = github_repo(url)?;
        let endpoint = format!("https://api.github.com/repos/{owner}/{repo}");
        let value: serde_json::Value = self
            .http
            .get(endpoint)
            .send()
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .ok()?;
        let pushed_at = value.get("pushed_at")?.as_str()?;
        let last_push = chrono::DateTime::parse_from_rfc3339(pushed_at).ok()?;
        Some(Utc::now().signed_duration_since(last_push).num_days())
    }

    /// Deterministic download URL for a published extension version.
    #[allow(dead_code)] // consumed by the audit/rollback milestone
    pub fn download_url(uuid: &str, version_tag: u64) -> String {
        format!("{API}/download-extension/{uuid}.shell-extension.zip?version_tag={version_tag}")
    }
}

/// Extract `owner/repo` from a GitHub URL, tolerating a trailing slash or
/// `.git` suffix. Returns None for non-GitHub hosts or malformed URLs.
fn github_repo(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))?;
    let mut parts = rest.split('/');
    let owner = parts.next()?.to_string();
    let repo = parts.next()?.to_string();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((owner, repo))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote() -> RemoteExtension {
        let mut map = HashMap::new();
        map.insert(
            "51".to_string(),
            VersionInfo {
                pk: 76105,
                version: 110,
            },
        );
        RemoteExtension {
            uuid: "dash-to-dock@micxgx.gmail.com".to_string(),
            name: "Dash to Dock".to_string(),
            creator: "michele_g".to_string(),
            description: String::new(),
            pk: 307,
            downloads: 12_480_247,
            version: Some(110),
            url: String::new(),
            icon: String::new(),
            screenshot: String::new(),
            shell_version_map: map,
        }
    }

    #[test]
    fn asset_urls_are_resolved() {
        assert_eq!(
            EgoClient::asset_url("/extension-data/icons/icon_1.png"),
            Some("https://extensions.gnome.org/extension-data/icons/icon_1.png".to_string())
        );
        assert_eq!(EgoClient::asset_url(""), None);
    }

    #[test]
    fn download_url_is_stable() {
        assert_eq!(
            EgoClient::download_url("dash-to-dock@micxgx.gmail.com", 76105),
            "https://extensions.gnome.org/download-extension/dash-to-dock@micxgx.gmail.com.shell-extension.zip?version_tag=76105"
        );
    }

    #[test]
    fn version_tag_matches_exact_shell() {
        assert_eq!(remote().version_tag_for("51"), Some(76105));
    }

    #[test]
    fn version_tag_falls_back_to_series() {
        assert_eq!(remote().version_tag_for("51.2"), Some(76105));
    }

    #[test]
    fn unsupported_shell_has_no_version_tag() {
        assert_eq!(remote().version_tag_for("45"), None);
    }

    #[test]
    fn github_repo_parsing() {
        assert_eq!(
            github_repo("https://github.com/arc2898/netmeter"),
            Some(("arc2898".to_string(), "netmeter".to_string()))
        );
        assert_eq!(
            github_repo("https://github.com/arc2898/netmeter.git/"),
            Some(("arc2898".to_string(), "netmeter".to_string()))
        );
        assert_eq!(github_repo("https://gitlab.com/foo/bar"), None);
    }

    #[test]
    #[ignore = "requires network access to extensions.gnome.org"]
    fn live_top() {
        let client = EgoClient::new().unwrap();
        let results = client.top("51", 12).unwrap();
        println!(
            "top returned {} results; first = {:?}",
            results.len(),
            results.first().map(|r| &r.name)
        );
        assert!(!results.is_empty());
    }

    #[test]
    #[ignore = "requires network access to extensions.gnome.org"]
    fn live_search() {
        let client = EgoClient::new().unwrap();
        let results = client.search("dash to dock", "51").unwrap();
        assert!(!results.is_empty());
        println!(
            "live search returned {} results; first = {} ({})",
            results.len(),
            results[0].name,
            results[0].uuid
        );
    }
}
