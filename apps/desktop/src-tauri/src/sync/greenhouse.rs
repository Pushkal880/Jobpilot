use async_trait::async_trait;
use chrono::DateTime;
use job_core::models::job::{AtsKind, OfficialityStatus};
use serde::Deserialize;
use uuid::Uuid;

use super::adapter::{
    make_normalized_job, strip_html_tags, AdapterError, AdapterStatus, CompatibilityEntry,
    FetchResult, JobSourceAdapter,
};

pub struct GreenhouseAdapter;

#[derive(Debug, Deserialize)]
struct GhResponse {
    jobs: Vec<GhJob>,
    #[serde(default)]
    meta: Option<GhMeta>,
}

#[derive(Debug, Deserialize)]
struct GhMeta {
    total: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct GhJob {
    id: u64,
    title: String,
    #[serde(default)]
    content: Option<String>,
    location: Option<GhLocation>,
    absolute_url: String,
    updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhLocation {
    name: Option<String>,
}

#[async_trait]
impl JobSourceAdapter for GreenhouseAdapter {
    fn ats_kind(&self) -> AtsKind {
        AtsKind::Greenhouse
    }

    fn compatibility(&self) -> CompatibilityEntry {
        CompatibilityEntry {
            provider: AtsKind::Greenhouse,
            endpoint_version: "v1".into(),
            last_fixture_update: "2026-12-24".into(),
            status: AdapterStatus::Supported,
            known_limitations: vec![
                "Some boards may require pagination for >500 jobs".into(),
            ],
        }
    }

    async fn fetch_jobs(
        &self,
        client: &reqwest::Client,
        company_id: Uuid,
        board_token: &str,
        _base_url: Option<&str>,
    ) -> Result<FetchResult, AdapterError> {
        let url = format!(
            "https://boards-api.greenhouse.io/v1/boards/{board_token}/jobs?content=true"
        );

        let resp = client
            .get(&url)
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    AdapterError::Timeout
                } else {
                    AdapterError::HttpError(e.to_string())
                }
            })?;

        let status = resp.status().as_u16();
        if status == 429 {
            return Err(AdapterError::RateLimited);
        }
        if status >= 500 {
            return Err(AdapterError::ServerError(status));
        }
        if !resp.status().is_success() {
            return Err(AdapterError::HttpError(format!("HTTP {status}")));
        }

        let body: GhResponse = resp
            .json()
            .await
            .map_err(|e| AdapterError::ParseError(e.to_string()))?;

        let total_reported = body.meta.and_then(|m| m.total);
        let fetched_count = body.jobs.len();
        let jobs = body
            .jobs
            .into_iter()
            .map(|j| {
                let location = j.location.and_then(|l| l.name);
                let remote = location
                    .as_deref()
                    .map(|l| l.to_lowercase().contains("remote"))
                    .unwrap_or(false);
                let description = j.content.map(|c| strip_html_tags(&c)).unwrap_or_default();
                let posted_at = j
                    .updated_at
                    .and_then(|d| DateTime::parse_from_rfc3339(&d).ok())
                    .map(|dt| dt.with_timezone(&chrono::Utc));

                make_normalized_job(
                    company_id,
                    AtsKind::Greenhouse,
                    j.id.to_string(),
                    j.title,
                    description,
                    location,
                    remote,
                    Some("Full-time".into()),
                    j.absolute_url.clone(),
                    j.absolute_url,
                    OfficialityStatus::Official,
                    posted_at,
                )
            })
            .collect();

        Ok(FetchResult {
            jobs,
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported,
            fetched_count,
            is_complete: true,
        })
    }
}

pub fn parse_greenhouse_fixture(json: &str, company_id: Uuid) -> Result<Vec<job_core::models::job::NormalizedJob>, AdapterError> {
    let body: GhResponse = serde_json::from_str(json)
        .map_err(|e| AdapterError::ParseError(e.to_string()))?;

    Ok(body
        .jobs
        .into_iter()
        .map(|j| {
            let location = j.location.and_then(|l| l.name);
            let remote = location
                .as_deref()
                .map(|l| l.to_lowercase().contains("remote"))
                .unwrap_or(false);
            let description = j.content.map(|c| strip_html_tags(&c)).unwrap_or_default();
            let posted_at = j
                .updated_at
                .and_then(|d| DateTime::parse_from_rfc3339(&d).ok())
                .map(|dt| dt.with_timezone(&chrono::Utc));

            make_normalized_job(
                company_id,
                AtsKind::Greenhouse,
                j.id.to_string(),
                j.title,
                description,
                location,
                remote,
                Some("Full-time".into()),
                j.absolute_url.clone(),
                j.absolute_url,
                OfficialityStatus::Official,
                posted_at,
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_greenhouse_fixture_into_normalized_jobs() {
        let fixture = include_str!("../../../../../fixtures/sources/greenhouse.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_greenhouse_fixture(fixture, company_id).unwrap();

        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].title, "Software Engineer, Backend");
        assert_eq!(jobs[0].source_ats, AtsKind::Greenhouse);
        assert!(jobs[0].description.contains("backend engineer"));
        assert!(!jobs[0].description.contains("<div>"));
        assert_eq!(jobs[0].company_id, company_id);
        assert_eq!(jobs[1].title, "Frontend Engineer");
        assert!(jobs[1].remote);
    }
}
