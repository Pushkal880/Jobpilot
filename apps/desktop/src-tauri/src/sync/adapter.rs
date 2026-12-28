use async_trait::async_trait;
use chrono::{DateTime, Utc};
use job_core::models::job::{AtsKind, NormalizedJob, OfficialityStatus};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("HTTP request failed: {0}")]
    HttpError(String),
    #[error("Response parse failed: {0}")]
    ParseError(String),
    #[error("Rate limited (HTTP 429)")]
    RateLimited,
    #[error("Server error (HTTP {0})")]
    ServerError(u16),
    #[error("Request timed out")]
    Timeout,
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchResult {
    pub jobs: Vec<NormalizedJob>,
    pub pages_expected: Option<usize>,
    pub pages_succeeded: usize,
    pub total_reported: Option<usize>,
    pub fetched_count: usize,
    pub is_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdapterStatus {
    Supported,
    Degraded,
    ManualOnly,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityEntry {
    pub provider: AtsKind,
    pub endpoint_version: String,
    pub last_fixture_update: String,
    pub status: AdapterStatus,
    pub known_limitations: Vec<String>,
}

#[async_trait]
pub trait JobSourceAdapter: Send + Sync {
    fn ats_kind(&self) -> AtsKind;
    fn compatibility(&self) -> CompatibilityEntry;

    async fn fetch_jobs(
        &self,
        client: &reqwest::Client,
        company_id: Uuid,
        board_token: &str,
        base_url: Option<&str>,
    ) -> Result<FetchResult, AdapterError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedAts {
    pub ats_kind: AtsKind,
    pub board_token: String,
    pub base_url: Option<String>,
}

pub fn detect_ats_from_url(raw_url: &str) -> Option<DetectedAts> {
    let parsed = Url::parse(raw_url).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?;

    if host == "boards-api.greenhouse.io" || host == "boards.greenhouse.io" {
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        // /v1/boards/{token}/jobs or /{token}/jobs/{id}
        if segments.len() >= 2 {
            let token = if segments[0] == "v1" && segments.len() >= 3 {
                segments[2].to_string()
            } else {
                segments[0].to_string()
            };
            return Some(DetectedAts {
                ats_kind: AtsKind::Greenhouse,
                board_token: token,
                base_url: None,
            });
        }
    }

    if host == "api.lever.co" || host == "jobs.lever.co" {
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        if !segments.is_empty() {
            let token = if segments[0] == "v0" && segments.len() >= 2 {
                segments[2].to_string()
            } else {
                segments[0].to_string()
            };
            return Some(DetectedAts {
                ats_kind: AtsKind::Lever,
                board_token: token,
                base_url: None,
            });
        }
    }

    if host == "api.ashbyhq.com" || host == "jobs.ashbyhq.com" {
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        if !segments.is_empty() {
            let token = if segments[0] == "posting-api" && segments.len() >= 3 {
                segments[2].to_string()
            } else {
                segments[0].to_string()
            };
            return Some(DetectedAts {
                ats_kind: AtsKind::Ashby,
                board_token: token,
                base_url: None,
            });
        }
    }

    if host == "api.smartrecruiters.com" || host == "jobs.smartrecruiters.com" {
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        if !segments.is_empty() {
            let token = if segments[0] == "v1" && segments.len() >= 3 {
                segments[2].to_string()
            } else {
                segments[0].to_string()
            };
            return Some(DetectedAts {
                ats_kind: AtsKind::SmartRecruiters,
                board_token: token,
                base_url: None,
            });
        }
    }

    // Workday: {tenant}.wd{1-5}.myworkdayjobs.com
    if host.ends_with(".myworkdayjobs.com") {
        let parts: Vec<&str> = host.split('.').collect();
        if parts.len() >= 3 {
            let tenant = parts[0].to_string();
            let wd_part = parts[1];
            if wd_part.starts_with("wd") && wd_part.len() == 3 {
                let site = parsed
                    .path_segments()
                    .and_then(|mut s| s.next().map(|seg| seg.to_string()))
                    .unwrap_or_else(|| "careers".to_string());
                return Some(DetectedAts {
                    ats_kind: AtsKind::Workday,
                    board_token: tenant,
                    base_url: Some(format!("https://{host}/wday/cxs/{}/{site}", parts[0])),
                });
            }
        }
    }

    None
}

pub fn strip_html_tags(html: &str) -> String {
    let mut result = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(ch),
            _ => {}
        }
    }
    result
}

pub fn make_normalized_job(
    company_id: Uuid,
    source_ats: AtsKind,
    external_id: String,
    title: String,
    description: String,
    location: Option<String>,
    remote: bool,
    employment_type: Option<String>,
    apply_url: String,
    source_url: String,
    officiality: OfficialityStatus,
    posted_at: Option<DateTime<Utc>>,
) -> NormalizedJob {
    let now = Utc::now();
    NormalizedJob {
        id: Uuid::new_v4(),
        company_id,
        source_ats,
        external_id,
        title,
        description,
        location,
        remote,
        employment_type,
        apply_url,
        source_url,
        officiality,
        posted_at,
        first_seen_at: now,
        last_seen_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_greenhouse_url() {
        let result = detect_ats_from_url("https://boards.greenhouse.io/stripe/jobs/12345").unwrap();
        assert_eq!(result.ats_kind, AtsKind::Greenhouse);
        assert_eq!(result.board_token, "stripe");
    }

    #[test]
    fn detect_lever_url() {
        let result = detect_ats_from_url("https://jobs.lever.co/netflix/abc123").unwrap();
        assert_eq!(result.ats_kind, AtsKind::Lever);
        assert_eq!(result.board_token, "netflix");
    }

    #[test]
    fn detect_ashby_url() {
        let result = detect_ats_from_url("https://jobs.ashbyhq.com/anthropic/job-id-1").unwrap();
        assert_eq!(result.ats_kind, AtsKind::Ashby);
        assert_eq!(result.board_token, "anthropic");
    }

    #[test]
    fn detect_smartrecruiters_url() {
        let result =
            detect_ats_from_url("https://jobs.smartrecruiters.com/Visa/sr-job-001").unwrap();
        assert_eq!(result.ats_kind, AtsKind::SmartRecruiters);
        assert_eq!(result.board_token, "Visa");
    }

    #[test]
    fn detect_workday_url() {
        let result = detect_ats_from_url("https://google.wd1.myworkdayjobs.com/careers").unwrap();
        assert_eq!(result.ats_kind, AtsKind::Workday);
        assert_eq!(result.board_token, "google");
        assert!(result.base_url.is_some());
    }

    #[test]
    fn reject_http_url() {
        assert!(detect_ats_from_url("http://boards.greenhouse.io/stripe").is_none());
    }

    #[test]
    fn strip_html_works() {
        assert_eq!(strip_html_tags("<p>Hello <b>world</b></p>"), "Hello world");
    }
}
