//! The public files the Windows app also reads from Audeze's servers: the newest
//! firmware version of each model and the notification feed.

use crate::date;
use maxwell_core::Model;
use serde::Deserialize;
use std::time::Duration;

/// There is no such file for the first Maxwell.
const FIRMWARE: [(Model, &str); 2] = [
    (
        Model::Maxwell2,
        "https://audeze-maxwell2.s3.us-east-1.amazonaws.com/maxwell-2-fw-pid.json",
    ),
    (
        Model::Maxwell2Anc,
        "https://audeze-maxwell2.s3.us-east-1.amazonaws.com/maxwell-2-anc-fw-pid.json",
    ),
];
const NEWS: &str =
    "https://audezesoftware.s3.us-west-1.amazonaws.com/Audeze_App/Notifications/Notifications.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    pub id: String,
    pub text: String,
    pub date: String,
    pub link: String,
    /// The feed's names of the headsets it is about. `None` means all of them.
    pub models: Option<Vec<String>>,
}

impl News {
    pub fn is_for(&self, model: Model) -> bool {
        let name = match model {
            Model::Maxwell => "Maxwell",
            Model::Maxwell2 => "Maxwell2",
            Model::Maxwell2Anc => "MaxwellANC",
        };
        let models = self.models.as_ref();
        models.is_none_or(|models| models.iter().any(|model| model == name))
    }
}

#[derive(Debug, Default)]
pub struct Findings {
    pub firmware: Vec<(Model, String)>,
    pub news: Vec<News>,
    pub errors: Vec<String>,
}

#[derive(Deserialize)]
struct FirmwareIndex {
    version: String,
}

#[derive(Deserialize)]
struct Feed {
    notifications: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: i64,
    text: Option<String>,
    link: Option<String>,
    created_at: String,
    expires_at: String,
    target_models: Option<Vec<String>>,
}

fn fetch<T: serde::de::DeserializeOwned>(agent: &ureq::Agent, url: &str) -> Result<T, ureq::Error> {
    agent.get(url).call()?.body_mut().read_json()
}

/// Blocks while it downloads the files.
pub fn look() -> Findings {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut findings = Findings::default();
    for (model, url) in FIRMWARE {
        match fetch::<FirmwareIndex>(&agent, url) {
            Ok(index) => {
                let version = plain(&index.version).to_owned();
                findings.firmware.push((model, version));
            }
            Err(error) => findings.errors.push(format!("Firmware check: {error}")),
        }
    }
    match fetch::<Feed>(&agent, NEWS) {
        Ok(feed) => findings.news = current(feed, &date::today()),
        Err(error) => findings.errors.push(format!("Notifications: {error}")),
    }
    findings
}

/// Text notifications that have not expired.
fn current(feed: Feed, today: &str) -> Vec<News> {
    let entries = feed.notifications.into_iter();
    entries
        .filter(|entry| entry.created_at.as_str() <= today && today <= entry.expires_at.as_str())
        .filter_map(|entry| {
            Some(News {
                id: format!("news-{}", entry.id),
                text: entry.text.filter(|text| !text.is_empty())?,
                date: date::pretty(&entry.created_at).unwrap_or_default(),
                link: entry
                    .link
                    .filter(|link| link.starts_with("https://"))
                    .unwrap_or_default(),
                models: entry.target_models,
            })
        })
        .collect()
}

/// Audeze writes some versions as "v1.0.5.7" and some without the "v".
pub fn plain(version: &str) -> &str {
    version.trim().trim_start_matches(['v', 'V'])
}

pub fn is_newer(candidate: &str, installed: &str) -> bool {
    let numbers = |version: &str| -> Option<Vec<u32>> {
        plain(version)
            .split('.')
            .map(|part| part.parse().ok())
            .collect()
    };
    match (numbers(candidate), numbers(installed)) {
        (Some(candidate), Some(installed)) => candidate > installed,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("v1.0.10.0", "1.0.9.9"));
        assert!(!is_newer("v1.0.5.7", "1.0.5.7"));
        assert!(!is_newer("1.0.5.6", "1.0.5.7"));
        assert!(!is_newer("garbage", "1.0.5.7"));
    }

    #[test]
    fn only_current_news_is_kept_and_knows_its_models() {
        let entry = |id: u32, text: &str, until: &str, models: &str| {
            format!(
                r#"{{"id":{id},"type":"text","text":{text},"link":"https://www.audeze.com/","imageUrl":null,
                    "createdAt":"2026 12 01","expiresAt":"{until}","targetModels":{models}}}"#
            )
        };
        let entries = [
            entry(1, r#""For everyone""#, "2026 12 31", "null"),
            entry(2, r#""For us""#, "2026 12 31", r#"["MaxwellANC"]"#),
            entry(
                3,
                r#""For others""#,
                "2026 12 31",
                r#"["Maxwell","Maxwell2"]"#,
            ),
            entry(4, r#""Over""#, "2026 12 25", "null"),
            entry(5, "null", "2026 12 31", "null"),
        ];
        let feed = format!(r#"{{"notifications":[{}]}}"#, entries.join(","));
        let news = current(serde_json::from_str(&feed).unwrap(), "2026 12 26");
        let texts = |model| -> Vec<_> {
            let news = news.iter().filter(|item| item.is_for(model));
            news.map(|item| item.text.as_str()).collect()
        };
        assert_eq!(texts(Model::Maxwell2Anc), ["For everyone", "For us"]);
        assert_eq!(texts(Model::Maxwell2), ["For everyone", "For others"]);
        assert_eq!(texts(Model::Maxwell), ["For everyone", "For others"]);
        assert_eq!(news[0].date, "01 Dec 2026");
    }
}
