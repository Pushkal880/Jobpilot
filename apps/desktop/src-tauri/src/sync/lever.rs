use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use job_core::models::job::{AtsKind, OfficialityStatus};
use serde::Deserialize;
use uuid::Uuid;

use super::adapter::{
    AdapterError, AdapterStatus, CompatibilityEntry, FetchResult, JobSourceAdapter,
    make_normalized_job, strip_html_tags,
};

pub struct LeverAdapter;

#[derive(Debug, Deserialize)]
struct LvJob {
    id: String,
    text: String,
    categories: LvCategories,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "descriptionPlain", default)]
    description_plain: Option<String>,
    #[serde(rename = "hostedUrl")]
    hosted_url: String,
    #[serde(rename = "applyUrl")]
    apply_url: String,
    #[serde(rename = "createdAt", default)]
    created_at: Option<i64>,
    #[serde(rename = "workplaceType", default)]
    workplace_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LvCategories {
    #[serde(default)]
    commitment: Option<String>,
    #[serde(default)]
    location: Option<String>,
}

#[async_trait]
impl JobSourceAdapter for LeverAdapter {
    fn ats_kind(&self) -> AtsKind {
        AtsKind::Lever
    }

    fn compatibility(&self) -> CompatibilityEntry {
        CompatibilityEntry {
            provider: AtsKind::Lever,
            endpoint_version: "v0".into(),
            last_fixture_update: "2026-12-24".into(),
            status: AdapterStatus::Supported,
            known_limitations: vec![],
        }
    }

    async fn fetch_jobs(
        &self,
        client: &reqwest::Client,
        company_id: Uuid,
        board_token: &str,
        _base_url: Option<&str>,
    ) -> Result<FetchResult, AdapterError> {
        let url = format!("https://api.lever.co/v0/postings/{board_token}?mode=json");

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

        let body: Vec<LvJob> = resp
            .json()
            .await
            .map_err(|e| AdapterError::ParseError(e.to_string()))?;

        let fetched_count = body.len();
        let jobs = body
            .into_iter()
            .map(|j| normalize_lever(j, company_id))
            .collect();

        Ok(FetchResult {
            jobs,
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(fetched_count),
            fetched_count,
            is_complete: true,
        })
    }
}

fn normalize_lever(j: LvJob, company_id: Uuid) -> job_core::models::job::NormalizedJob {
    let location = j.categories.location.clone();
    let remote = j
        .workplace_type
        .as_deref()
        .map(|wt| wt == "remote")
        .unwrap_or(false)
        || location
            .as_deref()
            .map(|l| l.to_lowercase().contains("remote"))
            .unwrap_or(false);
    let description = j
        .description_plain
        .or_else(|| j.description.map(|d| strip_html_tags(&d)))
        .unwrap_or_default();
    let employment_type = j.categories.commitment;
    let posted_at = j
        .created_at
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single());

    make_normalized_job(
        company_id,
        AtsKind::Lever,
        j.id,
        j.text,
        description,
        location,
        remote,
        employment_type,
        j.apply_url,
        j.hosted_url,
        OfficialityStatus::Official,
        posted_at,
    )
}

pub fn parse_lever_fixture(
    json: &str,
    company_id: Uuid,
) -> Result<Vec<job_core::models::job::NormalizedJob>, AdapterError> {
    let body: Vec<LvJob> =
        serde_json::from_str(json).map_err(|e| AdapterError::ParseError(e.to_string()))?;
    Ok(body
        .into_iter()
        .map(|j| normalize_lever(j, company_id))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lever_fixture_into_normalized_jobs() {
        let fixture = include_str!("../../../../../fixtures/sources/lever.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_lever_fixture(fixture, company_id).unwrap();

        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].title, "Senior Data Engineer");
        assert_eq!(jobs[0].source_ats, AtsKind::Lever);
        assert!(jobs[0].description.contains("data pipelines"));
        assert_eq!(jobs[1].title, "Machine Learning Engineer");
        assert!(jobs[1].remote);
    }
}
