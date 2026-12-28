use async_trait::async_trait;
use chrono::DateTime;
use job_core::models::job::{AtsKind, OfficialityStatus};
use serde::Deserialize;
use uuid::Uuid;

use super::adapter::{
    AdapterError, AdapterStatus, CompatibilityEntry, FetchResult, JobSourceAdapter,
    make_normalized_job, strip_html_tags,
};

pub struct AshbyAdapter;

#[derive(Debug, Deserialize)]
struct AshbyResponse {
    jobs: Vec<AshbyJob>,
}

#[derive(Debug, Deserialize)]
struct AshbyJob {
    id: String,
    title: String,
    #[serde(rename = "locationName", default)]
    location_name: Option<String>,
    #[serde(rename = "employmentType", default)]
    employment_type: Option<String>,
    #[serde(rename = "isRemote", default)]
    is_remote: bool,
    #[serde(rename = "descriptionHtml", default)]
    description_html: Option<String>,
    #[serde(rename = "descriptionPlain", default)]
    description_plain: Option<String>,
    #[serde(rename = "publishedDate", default)]
    published_date: Option<String>,
    #[serde(rename = "jobUrl")]
    job_url: String,
    #[serde(rename = "applyUrl", default)]
    apply_url: Option<String>,
}

#[async_trait]
impl JobSourceAdapter for AshbyAdapter {
    fn ats_kind(&self) -> AtsKind {
        AtsKind::Ashby
    }

    fn compatibility(&self) -> CompatibilityEntry {
        CompatibilityEntry {
            provider: AtsKind::Ashby,
            endpoint_version: "posting-api".into(),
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
        let url = format!("https://api.ashbyhq.com/posting-api/job-board/{board_token}");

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

        let body: AshbyResponse = resp
            .json()
            .await
            .map_err(|e| AdapterError::ParseError(e.to_string()))?;

        let fetched_count = body.jobs.len();
        let jobs = body
            .jobs
            .into_iter()
            .map(|j| normalize_ashby(j, company_id))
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

fn normalize_ashby(j: AshbyJob, company_id: Uuid) -> job_core::models::job::NormalizedJob {
    let description = j
        .description_plain
        .or_else(|| j.description_html.map(|h| strip_html_tags(&h)))
        .unwrap_or_default();
    let employment_type = j.employment_type.map(|et| {
        if et == "FullTime" {
            "Full-time".into()
        } else if et == "PartTime" {
            "Part-time".into()
        } else if et == "Contract" {
            "Contract".into()
        } else if et == "Intern" {
            "Internship".into()
        } else {
            et
        }
    });
    let posted_at = j
        .published_date
        .and_then(|d| DateTime::parse_from_rfc3339(&d).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));
    let apply_url = j.apply_url.unwrap_or_else(|| j.job_url.clone());

    make_normalized_job(
        company_id,
        AtsKind::Ashby,
        j.id,
        j.title,
        description,
        j.location_name,
        j.is_remote,
        employment_type,
        apply_url,
        j.job_url,
        OfficialityStatus::Official,
        posted_at,
    )
}

pub fn parse_ashby_fixture(
    json: &str,
    company_id: Uuid,
) -> Result<Vec<job_core::models::job::NormalizedJob>, AdapterError> {
    let body: AshbyResponse =
        serde_json::from_str(json).map_err(|e| AdapterError::ParseError(e.to_string()))?;
    Ok(body
        .jobs
        .into_iter()
        .map(|j| normalize_ashby(j, company_id))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ashby_fixture_into_normalized_jobs() {
        let fixture = include_str!("../../../../../fixtures/sources/ashby.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_ashby_fixture(fixture, company_id).unwrap();

        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].title, "Platform Engineer");
        assert_eq!(jobs[0].source_ats, AtsKind::Ashby);
        assert!(jobs[0].description.contains("cloud infrastructure"));
        assert_eq!(jobs[1].title, "Full Stack Engineer, New Grad");
        assert!(jobs[1].remote);
        assert_eq!(jobs[1].employment_type.as_deref(), Some("Full-time"));
    }
}
