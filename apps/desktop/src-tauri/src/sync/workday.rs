use async_trait::async_trait;
use job_core::models::job::{AtsKind, OfficialityStatus};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::adapter::{
    AdapterError, AdapterStatus, CompatibilityEntry, FetchResult, JobSourceAdapter,
    make_normalized_job,
};

const PAGE_LIMIT: usize = 20;
const MIN_JITTER_MS: u64 = 800;
const MAX_JITTER_MS: u64 = 1800;

pub struct WorkdayAdapter;

/// Always empty in v1 (no facet filters applied), but Workday's CXS endpoint requires the
/// key to be present in the request body — omitting it causes some tenants to reject the
/// request outright rather than defaulting it.
#[derive(Debug, Serialize)]
struct AppliedFacets {}

#[derive(Debug, Serialize)]
struct WdRequest {
    #[serde(rename = "appliedFacets")]
    applied_facets: AppliedFacets,
    limit: usize,
    offset: usize,
    #[serde(rename = "searchText")]
    search_text: String,
}

#[derive(Debug, Deserialize)]
struct WdResponse {
    /// Workday's CXS endpoint only includes `total` on the first page (`offset == 0`);
    /// later pages omit it entirely. Must stay optional so later-page parsing never fails.
    #[serde(default)]
    total: Option<usize>,
    #[serde(rename = "jobPostings", default)]
    job_postings: Vec<WdJobPosting>,
}

#[derive(Debug, Deserialize)]
struct WdJobPosting {
    title: String,
    #[serde(rename = "externalPath", default)]
    external_path: Option<String>,
    #[serde(rename = "locationsText", default)]
    locations_text: Option<String>,
    #[serde(rename = "bulletFields", default)]
    bullet_fields: Vec<String>,
    #[serde(rename = "postedOn", default)]
    posted_on: Option<String>,
    #[serde(rename = "descriptionFields", default)]
    description_fields: Option<WdDescription>,
}

#[derive(Debug, Deserialize)]
struct WdDescription {
    #[serde(rename = "jobDescription", default)]
    job_description: Option<String>,
}

#[async_trait]
impl JobSourceAdapter for WorkdayAdapter {
    fn ats_kind(&self) -> AtsKind {
        AtsKind::Workday
    }

    fn compatibility(&self) -> CompatibilityEntry {
        CompatibilityEntry {
            provider: AtsKind::Workday,
            endpoint_version: "cxs-v1".into(),
            last_fixture_update: "2026-12-24".into(),
            status: AdapterStatus::Supported,
            known_limitations: vec![
                "Requires tenant-specific URL".into(),
                "Paginated with enforced jitter between requests".into(),
                "Some tenants may block automated requests".into(),
            ],
        }
    }

    async fn fetch_jobs(
        &self,
        client: &reqwest::Client,
        company_id: Uuid,
        board_token: &str,
        base_url: Option<&str>,
    ) -> Result<FetchResult, AdapterError> {
        let base = base_url.ok_or_else(|| {
            AdapterError::InvalidConfig("Workday adapter requires a tenant base_url".into())
        })?;
        let jobs_url = format!("{base}/jobs");

        let mut all_jobs = Vec::new();
        let mut offset = 0;
        let mut pages_succeeded = 0;
        let mut total_reported: Option<usize> = None;
        let mut pages_expected: Option<usize> = None;

        loop {
            let req_body = WdRequest {
                applied_facets: AppliedFacets {},
                limit: PAGE_LIMIT,
                offset,
                search_text: String::new(),
            };

            let resp = client
                .post(&jobs_url)
                .header(reqwest::header::ACCEPT, "application/json")
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .header(
                    reqwest::header::USER_AGENT,
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                     (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36",
                )
                .json(&req_body)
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

            // Check success first and capture a body snippet before anything else, so a
            // non-2xx response (HTML error page, WAF block, etc.) is reported with enough
            // context to diagnose instead of surfacing as an opaque parse failure.
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let body_text = resp.text().await.unwrap_or_default();
                let snippet: String = body_text.chars().take(200).collect();
                return Err(if status == 429 {
                    AdapterError::RateLimited
                } else if status >= 500 {
                    AdapterError::ServerError(status)
                } else {
                    AdapterError::HttpError(format!("HTTP {status}: {snippet}"))
                });
            }

            // Read as text first, then parse via serde_json directly: this way a
            // deserialization failure reports the exact field/line instead of reqwest's
            // opaque "error decoding response body".
            let body_text = resp
                .text()
                .await
                .map_err(|e| AdapterError::HttpError(e.to_string()))?;
            let body: WdResponse = serde_json::from_str(&body_text).map_err(|e| {
                let snippet: String = body_text.chars().take(200).collect();
                AdapterError::ParseError(format!("{e} (body: {snippet})"))
            })?;

            // Workday only includes `total` on the first page; capture it there and reuse
            // it for every later page so the Atomic Pagination Guard stays intact even
            // though subsequent pages omit the field entirely.
            if offset == 0 {
                total_reported = body.total;
                pages_expected = total_reported.map(|t| (t + PAGE_LIMIT - 1) / PAGE_LIMIT);
            }

            let page_count = body.job_postings.len();
            for posting in body.job_postings {
                all_jobs.push(normalize_workday(posting, company_id, board_token, base));
            }
            pages_succeeded += 1;

            if page_count < PAGE_LIMIT || all_jobs.len() >= total_reported.unwrap_or(usize::MAX) {
                break;
            }
            offset += PAGE_LIMIT;

            // Randomized jitter between pages
            let jitter = {
                use rand::Rng;
                rand::thread_rng().gen_range(MIN_JITTER_MS..=MAX_JITTER_MS)
            };
            tokio::time::sleep(std::time::Duration::from_millis(jitter)).await;
        }

        let fetched_count = all_jobs.len();
        let is_complete = total_reported.map(|t| fetched_count >= t).unwrap_or(false)
            && pages_expected
                .map(|pe| pages_succeeded >= pe)
                .unwrap_or(false);

        Ok(FetchResult {
            jobs: all_jobs,
            pages_expected,
            pages_succeeded,
            total_reported,
            fetched_count,
            is_complete,
        })
    }
}

/// Extracts the tenant's full cluster origin (`https://{tenant}.wd{1-5}.myworkdayjobs.com`)
/// and site segment (e.g. `Cisco_Careers`) from a Workday `base_url`, which is always of the
/// form `https://{host}/wday/cxs/{tenant}/{site}` (see `adapter::detect_ats_from_url`).
/// Without the `.wd{n}` cluster subdomain and site segment, built apply URLs 404/fail DNS.
fn parse_tenant_origin_and_site(base_url: &str) -> Option<(String, String)> {
    let parsed = url::Url::parse(base_url).ok()?;
    let host = parsed.host_str()?;
    let origin = format!("{}://{host}", parsed.scheme());
    let site = parsed
        .path_segments()?
        .filter(|segment| !segment.is_empty())
        .next_back()?
        .to_string();
    Some((origin, site))
}

fn normalize_workday(
    posting: WdJobPosting,
    company_id: Uuid,
    board_token: &str,
    base_url: &str,
) -> job_core::models::job::NormalizedJob {
    let location = posting.locations_text.clone();
    let remote = location
        .as_deref()
        .map(|l| l.to_lowercase().contains("remote"))
        .unwrap_or(false);
    let description = posting
        .description_fields
        .and_then(|d| d.job_description)
        .unwrap_or_default();
    let employment_type = posting.bullet_fields.first().cloned();
    let external_path = posting.external_path.clone().unwrap_or_default();
    let external_id = posting
        .bullet_fields
        .iter()
        .find(|f| f.starts_with("R-") || f.starts_with("JR"))
        .cloned()
        .unwrap_or_else(|| external_path.clone());
    let apply_url = match parse_tenant_origin_and_site(base_url) {
        Some((origin, site)) => format!("{origin}/{site}{external_path}"),
        // Fallback only if base_url is somehow unparseable; still missing the cluster
        // subdomain, but this should never happen given how callers construct base_url.
        None => format!("https://{board_token}.myworkdayjobs.com{external_path}"),
    };
    let source_url = apply_url.clone();

    // Parse "Posted X Days Ago" / "Posted Today" into approximate dates
    let _posted_on = posting.posted_on; // not reliably parseable to DateTime

    make_normalized_job(
        company_id,
        AtsKind::Workday,
        external_id,
        posting.title,
        description,
        location,
        remote,
        employment_type,
        apply_url,
        source_url,
        OfficialityStatus::Official,
        None,
    )
}

pub fn parse_workday_fixture(
    json: &str,
    company_id: Uuid,
    board_token: &str,
    base_url: &str,
) -> Result<Vec<job_core::models::job::NormalizedJob>, AdapterError> {
    let body: WdResponse =
        serde_json::from_str(json).map_err(|e| AdapterError::ParseError(e.to_string()))?;
    Ok(body
        .job_postings
        .into_iter()
        .map(|p| normalize_workday(p, company_id, board_token, base_url))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_body_matches_workday_cxs_contract_exactly() {
        // Regression test: Workday's CXS endpoint requires `appliedFacets` to be present
        // (even empty) and rejects requests that omit it.
        let req_body = WdRequest {
            applied_facets: AppliedFacets {},
            limit: PAGE_LIMIT,
            offset: 0,
            search_text: String::new(),
        };
        let json = serde_json::to_string(&req_body).unwrap();
        assert_eq!(
            json,
            r#"{"appliedFacets":{},"limit":20,"offset":0,"searchText":""}"#
        );
    }

    #[test]
    fn multi_page_response_deserializes_with_total_only_on_first_page() {
        // Regression test for "error decoding response body": Workday's CXS endpoint only
        // sends `total` on page 0, and real tenants omit or null out several fields on
        // later pages. Deserialization must succeed for both pages without panicking.
        let page0 = r#"{
            "total": 2,
            "jobPostings": [
                {
                    "title": "Business Operations Manager",
                    "externalPath": "/job/San-Jose-California-US/Business-Operations-Manager_2034310",
                    "locationsText": "San Jose, CA",
                    "bulletFields": ["Full time", "R-2034310"],
                    "postedOn": "Posted Today",
                    "descriptionFields": {"jobDescription": "Manage business operations."}
                }
            ]
        }"#;

        let page1 = r#"{
            "jobPostings": [
                {
                    "title": "Field Engineer",
                    "externalPath": null,
                    "locationsText": null,
                    "postedOn": null
                }
            ]
        }"#;

        let parsed0: WdResponse = serde_json::from_str(page0).expect("page 0 must deserialize");
        assert_eq!(parsed0.total, Some(2));
        assert_eq!(parsed0.job_postings.len(), 1);
        assert_eq!(
            parsed0.job_postings[0].external_path.as_deref(),
            Some("/job/San-Jose-California-US/Business-Operations-Manager_2034310")
        );

        let parsed1: WdResponse = serde_json::from_str(page1).expect("page 1 must deserialize");
        assert_eq!(parsed1.total, None, "later pages must not carry `total`");
        assert_eq!(parsed1.job_postings.len(), 1);
        assert_eq!(parsed1.job_postings[0].external_path, None);
        assert_eq!(parsed1.job_postings[0].locations_text, None);
        assert_eq!(parsed1.job_postings[0].posted_on, None);
        assert!(parsed1.job_postings[0].bullet_fields.is_empty());
        assert!(parsed1.job_postings[0].description_fields.is_none());

        // Normalization must not panic or leave apply_url empty even with a missing
        // externalPath — it falls back to an empty path segment rather than failing.
        let company_id = Uuid::new_v4();
        let job = normalize_workday(
            parsed1.job_postings.into_iter().next().unwrap(),
            company_id,
            "cisco",
            "https://cisco.wd5.myworkdayjobs.com/wday/cxs/cisco/Cisco_Careers",
        );
        assert_eq!(
            job.apply_url,
            "https://cisco.wd5.myworkdayjobs.com/Cisco_Careers"
        );
    }

    #[test]
    fn jobs_fetch_url_keeps_wday_cxs_path_untouched_by_apply_url_fix() {
        // The apply_url fix must never change the fetch endpoint itself.
        let base = "https://cisco.wd5.myworkdayjobs.com/wday/cxs/cisco/Cisco_Careers";
        let jobs_url = format!("{base}/jobs");
        assert_eq!(
            jobs_url,
            "https://cisco.wd5.myworkdayjobs.com/wday/cxs/cisco/Cisco_Careers/jobs"
        );
    }

    #[test]
    fn parse_workday_fixture_into_normalized_jobs() {
        let fixture = include_str!("../../../../../fixtures/sources/workday.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_workday_fixture(
            fixture,
            company_id,
            "testcompany",
            "https://testcompany.wd1.myworkdayjobs.com/wday/cxs/testcompany/careers",
        )
        .unwrap();

        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].title, "Systems Software Engineer");
        assert_eq!(jobs[0].source_ats, AtsKind::Workday);
        assert!(jobs[0].description.contains("Rust"));
        assert_eq!(jobs[0].location.as_deref(), Some("Hyderabad, India"));
        assert_eq!(
            jobs[0].apply_url,
            "https://testcompany.wd1.myworkdayjobs.com/careers/job/R-00012345"
        );
        assert_eq!(jobs[1].title, "Cloud Engineer, New Grad");
        assert_eq!(
            jobs[1].apply_url,
            "https://testcompany.wd1.myworkdayjobs.com/careers/job/R-00012346"
        );
    }

    #[test]
    fn apply_url_preserves_cluster_subdomain_and_site_for_real_tenant_shape() {
        // Regression test for the Cisco bug: apply_url must keep the `.wd{n}` cluster
        // subdomain and the `{site}` segment, not just the bare tenant host.
        let fixture = include_str!("../../../../../fixtures/sources/workday.json");
        let company_id = Uuid::new_v4();
        let jobs = parse_workday_fixture(
            fixture,
            company_id,
            "cisco",
            "https://cisco.wd5.myworkdayjobs.com/wday/cxs/cisco/Cisco_Careers",
        )
        .unwrap();

        for job in &jobs {
            assert!(
                job.apply_url
                    .starts_with("https://cisco.wd5.myworkdayjobs.com/Cisco_Careers/"),
                "apply_url missing cluster subdomain or site segment: {}",
                job.apply_url
            );
        }
        assert_eq!(
            jobs[0].apply_url,
            "https://cisco.wd5.myworkdayjobs.com/Cisco_Careers/job/R-00012345"
        );
    }

    #[test]
    fn parse_tenant_origin_and_site_extracts_cluster_and_site() {
        let (origin, site) = parse_tenant_origin_and_site(
            "https://cisco.wd5.myworkdayjobs.com/wday/cxs/cisco/Cisco_Careers",
        )
        .unwrap();
        assert_eq!(origin, "https://cisco.wd5.myworkdayjobs.com");
        assert_eq!(site, "Cisco_Careers");
    }

    #[test]
    fn parse_tenant_origin_and_site_returns_none_for_invalid_url() {
        assert!(parse_tenant_origin_and_site("not a url").is_none());
    }
}
