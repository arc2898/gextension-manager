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
use reqwest::blocking::Client;
use serde::Deserialize;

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
#[derive(Debug, Clone, Deserialize)]
pub struct RemoteExtension {
    pub uuid: String,
    pub name: String,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub description: String,
    pub pk: u64,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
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

struct Cached {
    at: Instant,
    results: Vec<RemoteExtension>,
}

pub struct EgoClient {
    http: Client,
    cache: RefCell<HashMap<String, Cached>>,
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
        })
    }

    /// Search the extension site, filtered for the running Shell version.
    pub fn search(&self, query: &str, shell_version: &str) -> Result<Vec<RemoteExtension>> {
        let mut url = reqwest::Url::parse(&format!("{API}/extension-query/"))
            .context("invalid extensions.gnome.org URL")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("search", query);
            pairs.append_pair("shell_version", shell_version);
            pairs.append_pair("page", "1");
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

    /// Deterministic download URL for a published extension version.
    #[allow(dead_code)] // consumed by the audit/rollback milestone
    pub fn download_url(uuid: &str, version_tag: u64) -> String {
        format!("{API}/download-extension/{uuid}.shell-extension.zip?version_tag={version_tag}")
    }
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
            url: String::new(),
            icon: String::new(),
            screenshot: String::new(),
            shell_version_map: map,
        }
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
