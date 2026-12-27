use async_trait::async_trait;
use chrono::DateTime;
use job_core::models::job::{AtsKind, OfficialityStatus};
use serde::Deserialize;
use uuid::Uuid;

use super::adapter::{
    make_normalized_job, AdapterError, AdapterStatus, CompatibilityEntry, FetchResult,
    JobSourceAdapter,
};

pub struct SmartRecruitersAdapter;

#[derive(Debug, Deserialize)]
struct SrResponse {
    #[serde(rename = "totalFound")]
    total_found: usize,
    content: Vec<SrJob>,
}

#[derive(Debug, Deserialize)]
struct SrJob {
    id: String,
    name: String,
    location: SrLocation,
    #[serde(rename = "typeOfEmployment", default)]
    type_of_employment: Option<SrLabel>,
    #[serde(rename = "releasedDate", default)]
    released_date: Option<String>,
    actions: SrActions,
    #[serde(rename = "jobDescription", default)]
    job_description: Option<String>,
    #[serde(default)]
    ref_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SrLocation {
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    #[serde(default)]
    remote: bool,
}

#[derive(Debug, Deserialize)]
struct SrLabel {
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SrActions {
    #[serde(rename = "applyOnWeb")]
    apply_on_web: Option<SrApplyUrl>,
}

#[derive(Debug, Deserialize)]
struct SrApplyUrl {
    url: String,
}

#[async_trait]
impl JobSourceAdapter for SmartRecruitersAdapter {
    fn ats_kind(&self) -> AtsKind {
        AtsKind::SmartRecruiters
    }

    fn compatibility(&self) -> CompatibilityEntry {
        CompatibilityEntry {
            provider: AtsKind::SmartRecruiters,
            endpoint_version: "v1".into(),
            last_fixture_update: "2026-12-24".into(),
            status: AdapterStatus::Supported,
            known_limitations: vec![
                "Pagination via offset/limit; large boards may require multiple pages".into(),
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
            "https://api.smartrecruiters.com/v1/companies/{board_token}/postings"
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

        let body: SrResponse = resp
            .json()
            .await
            .map_err(|e| AdapterError::ParseError(e.to_string()))?;

        let total_reported = Some(body.total_found);
        let fetched_count = body.content.len();
        let jobs = body
            .content
            .into_iter()
            .map(|j| normalize_sr(j, company_id))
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

fn normalize_sr(j: SrJob, company_id: Uuid) -> job_core::models::job::NormalizedJob {
    let location = match (&j.location.city, &j.location.country) {
        (Some(city), Some(country)) => Some(format!("{city}, {country}")),
        (Some(city), None) => Some(city.clone()),
        (None, Some(country)) => Some(country.clone()),
        (None, None) => None,
    };
    let employment_type = j.type_of_employment.and_then(|t| t.label);
    let posted_at = j
        .released_date
        .and_then(|d| DateTime::parse_from_rfc3339(&d).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));
    let apply_url = j
        .actions
        .apply_on_web
        .map(|a| a.url)
        .unwrap_or_default();
    let source_url = j.ref_url.unwrap_or_default();
    let description = j.job_description.unwrap_or_default();

    make_normalized_job(
        company_id,
        AtsKind::SmartRecruiters,
        j.id,
        j.name,
        description,
        location,
        j.location.remote,
        employment_type,
        apply_url,
        source_url,
        OfficialityStatus::Official,
        posted_at,
    )
}

pub fn parse_smartrecruiters_fixture(json: &str, company_id: Uuid) -> Result<Vec<job_core::models::job::NormalizedJob>, AdapterError> {
    let body: SrResponse = serde_json::from_str(json)
        .map_err(|e| AdapterError::ParseError(e.to_string()))?;
    Ok(body.content.into_iter().map(|j| normalize_sr(j, company_id)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_smartrecruiters_fixture_into_normalized_jobs() {
        let fixture = include_str!("../../../../../fixtures/sources/smartrecruiters.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_smartrecruiters_fixture(fixture, company_id).unwrap();

        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].title, "DevOps Engineer");
        assert_eq!(jobs[0].source_ats, AtsKind::SmartRecruiters);
        assert!(jobs[0].description.contains("DevOps"));
        assert_eq!(jobs[0].location.as_deref(), Some("Bangalore, IN"));
        assert_eq!(jobs[1].title, "QA Automation Engineer");
        assert!(jobs[1].remote);
    }
}
