use crate::error::{HostError, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub html_url: String,
    #[serde(default)]
    pub body: String,
}
pub async fn check(client: &Client, current: &str, endpoint: &str) -> Result<Option<ReleaseInfo>> {
    let url =
        reqwest::Url::parse(endpoint).map_err(|_| HostError::message("invalid update endpoint"))?;
    if url.scheme() != "https"
        || url.host_str() != Some("api.github.com")
        || url.path() != "/repos/mzbgq29-ui/WhaleTalk-Android/releases/latest"
    {
        return Err(HostError::message(
            "update endpoint must be the pinned GitHub release API",
        ));
    }
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "WhaleTalk-Desktop")
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(HostError::message(format!(
            "update check failed ({})",
            response.status()
        )));
    }
    let release: ReleaseInfo = response.json().await?;
    Ok((version_cmp(&release.tag_name, current) == Ordering::Greater).then_some(release))
}
pub fn version_cmp(left: &str, right: &str) -> Ordering {
    let parse = |value: &str| {
        value
            .trim_start_matches('v')
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let a = parse(left);
    let b = parse(right);
    (0..a.len().max(b.len()))
        .map(|i| {
            (
                a.get(i).copied().unwrap_or(0),
                b.get(i).copied().unwrap_or(0),
            )
        })
        .find_map(|(x, y)| (x != y).then_some(x.cmp(&y)))
        .unwrap_or(Ordering::Equal)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_versions_safely() {
        assert_eq!(version_cmp("v2.0.0", "1.9.10"), Ordering::Greater);
        assert_eq!(version_cmp("v1.10.0", "1.9.7"), Ordering::Greater);
        assert_eq!(version_cmp("1.9.7", "v1.9.7"), Ordering::Equal);
        assert_eq!(version_cmp("garbage", "0.0.0"), Ordering::Equal);
    }
}
