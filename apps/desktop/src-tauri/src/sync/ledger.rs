use blake3;
use chrono::Utc;
use job_core::models::job::NormalizedJob;
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use super::adapter::FetchResult;

pub fn compute_identity_key(company_id: &Uuid, source_ats: &str, external_id: &str) -> String {
    let input = format!("{company_id}|{source_ats}|{external_id}");
    blake3::hash(input.as_bytes()).to_hex().to_string()
}

#[derive(Debug, Clone)]
pub struct LedgerOutcome {
    pub new_jobs: usize,
    pub updated_jobs: usize,
    pub reopened_jobs: usize,
    pub possibly_closed_jobs: usize,
    pub skipped_incomplete: bool,
}

pub async fn process_fetch_result(
    pool: &SqlitePool,
    company_id: &Uuid,
    ats_kind_str: &str,
    result: &FetchResult,
    match_score_fn: Option<&(dyn Fn(&NormalizedJob) -> (f64, Vec<String>) + Send + Sync)>,
) -> Result<LedgerOutcome, sqlx::Error> {
    let now = Utc::now().to_rfc3339();
    let company_id_str = company_id.to_string();
    let mut new_jobs = 0usize;
    let mut updated_jobs = 0usize;
    let mut reopened_jobs = 0usize;

    for job in &result.jobs {
        let ats_str = serde_json::to_value(&job.source_ats)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "other".to_string());
        let identity_key = compute_identity_key(company_id, &ats_str, &job.external_id);

        let existing_job = sqlx::query(
            "SELECT id FROM jobs WHERE company_id = ? AND source_ats = ? AND external_id = ?",
        )
        .bind(&company_id_str)
        .bind(&ats_str)
        .bind(&job.external_id)
        .fetch_optional(pool)
        .await?;

        let job_db_id = if let Some(row) = existing_job {
            let id: String = row.get("id");
            sqlx::query(
                "UPDATE jobs SET title = ?, description = ?, location = ?, remote = ?, \
                 employment_type = ?, apply_url = ?, source_url = ?, officiality = ?, \
                 last_seen_at = ? WHERE id = ?",
            )
            .bind(&job.title)
            .bind(&job.description)
            .bind(&job.location)
            .bind(job.remote as i32)
            .bind(&job.employment_type)
            .bind(&job.apply_url)
            .bind(&job.source_url)
            .bind(
                &serde_json::to_value(&job.officiality)
                    .unwrap()
                    .as_str()
                    .unwrap_or("unverified"),
            )
            .bind(&now)
            .bind(&id)
            .execute(pool)
            .await?;
            updated_jobs += 1;

            // Update delivery last_seen_at and handle reopened
            let delivery =
                sqlx::query("SELECT id, state FROM job_deliveries WHERE identity_key = ?")
                    .bind(&identity_key)
                    .fetch_optional(pool)
                    .await?;
            if let Some(d_row) = delivery {
                let d_id: String = d_row.get("id");
                let state: String = d_row.get("state");
                if state == "closed" || state == "possibly_closed" {
                    sqlx::query("UPDATE job_deliveries SET state = 'reopened', last_seen_at = ? WHERE id = ?")
                        .bind(&now)
                        .bind(&d_id)
                        .execute(pool)
                        .await?;
                    reopened_jobs += 1;
                } else {
                    sqlx::query("UPDATE job_deliveries SET last_seen_at = ? WHERE id = ?")
                        .bind(&now)
                        .bind(&d_id)
                        .execute(pool)
                        .await?;
                }
            }
            id
        } else {
            let new_id = Uuid::new_v4().to_string();
            let posted_at = job.posted_at.map(|dt| dt.to_rfc3339());
            sqlx::query(
                "INSERT INTO jobs (id, company_id, source_ats, external_id, title, description, \
                 location, remote, employment_type, apply_url, source_url, officiality, posted_at, \
                 first_seen_at, last_seen_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&new_id)
            .bind(&company_id_str)
            .bind(&ats_str)
            .bind(&job.external_id)
            .bind(&job.title)
            .bind(&job.description)
            .bind(&job.location)
            .bind(job.remote as i32)
            .bind(&job.employment_type)
            .bind(&job.apply_url)
            .bind(&job.source_url)
            .bind(
                &serde_json::to_value(&job.officiality)
                    .unwrap()
                    .as_str()
                    .unwrap_or("unverified"),
            )
            .bind(&posted_at)
            .bind(&now)
            .bind(&now)
            .execute(pool)
            .await?;

            let (score, reasons) = match match_score_fn {
                Some(f) => f(job),
                None => (0.0, vec![]),
            };
            let reasons_json = serde_json::to_string(&reasons).unwrap_or_else(|_| "[]".into());
            let delivery_id = Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO job_deliveries (id, job_id, identity_key, state, match_score, \
                 match_reasons_json, delivered_at, last_seen_at) \
                 VALUES (?, ?, ?, 'new', ?, ?, ?, ?)",
            )
            .bind(&delivery_id)
            .bind(&new_id)
            .bind(&identity_key)
            .bind(score)
            .bind(&reasons_json)
            .bind(&now)
            .bind(&now)
            .execute(pool)
            .await?;

            new_jobs += 1;
            new_id
        };

        let _ = job_db_id;
    }

    // Atomic Pagination Guard: only mark jobs as possibly_closed if the fetch was complete
    let mut possibly_closed_jobs = 0usize;
    if result.is_complete {
        let pages_ok = result
            .pages_expected
            .map(|pe| result.pages_succeeded >= pe)
            .unwrap_or(false);
        let count_ok = result
            .total_reported
            .map(|tr| result.fetched_count >= tr)
            .unwrap_or(false);

        if pages_ok && count_ok {
            let fetched_external_ids: Vec<String> =
                result.jobs.iter().map(|j| j.external_id.clone()).collect();

            let open_jobs = sqlx::query(
                "SELECT j.id, j.external_id, jd.id AS delivery_id, jd.state \
                 FROM jobs j JOIN job_deliveries jd ON jd.job_id = j.id \
                 WHERE j.company_id = ? AND j.source_ats = ? \
                 AND jd.state IN ('new', 'reopened', 'all_open', 'saved')",
            )
            .bind(&company_id_str)
            .bind(ats_kind_str)
            .fetch_all(pool)
            .await?;

            for row in open_jobs {
                let ext_id: String = row.get("external_id");
                let d_id: String = row.get("delivery_id");
                let state: String = row.get("state");
                if !fetched_external_ids.contains(&ext_id) {
                    if state == "saved" || state == "applied" {
                        continue;
                    }
                    sqlx::query(
                        "UPDATE job_deliveries SET state = 'closed', last_seen_at = ? WHERE id = ?",
                    )
                    .bind(&now)
                    .bind(&d_id)
                    .execute(pool)
                    .await?;
                    possibly_closed_jobs += 1;
                }
            }
        }
    }

    Ok(LedgerOutcome {
        new_jobs,
        updated_jobs,
        reopened_jobs,
        possibly_closed_jobs,
        skipped_incomplete: !result.is_complete,
    })
}

pub async fn mark_delivered(pool: &SqlitePool, delivery_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE job_deliveries SET state = 'all_open' WHERE id = ? AND state = 'new'")
        .bind(delivery_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn update_delivery_status(
    pool: &SqlitePool,
    delivery_id: &str,
    new_state: &str,
) -> Result<(), sqlx::Error> {
    let valid_states = ["new", "reopened", "all_open", "saved", "applied", "closed"];
    if !valid_states.contains(&new_state) {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE job_deliveries SET state = ?, last_seen_at = ? WHERE id = ?")
        .bind(new_state)
        .bind(&now)
        .bind(delivery_id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::sync::adapter::FetchResult;
    use job_core::models::job::{AtsKind, NormalizedJob, OfficialityStatus};

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let pool = db::init_pool_at(&path).await.unwrap();
        std::mem::forget(dir);
        pool
    }

    fn make_job(external_id: &str, company_id: Uuid) -> NormalizedJob {
        NormalizedJob {
            id: Uuid::new_v4(),
            company_id,
            source_ats: AtsKind::Greenhouse,
            external_id: external_id.into(),
            title: format!("Job {external_id}"),
            description: "A test job".into(),
            location: Some("Remote".into()),
            remote: true,
            employment_type: Some("Full-time".into()),
            apply_url: format!("https://example.com/apply/{external_id}"),
            source_url: format!("https://example.com/jobs/{external_id}"),
            officiality: OfficialityStatus::Official,
            posted_at: None,
            first_seen_at: Utc::now(),
            last_seen_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn new_jobs_get_delivered_state() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();

        let result = FetchResult {
            jobs: vec![make_job("ext-1", Uuid::parse_str(&cid).unwrap())],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };

        let outcome = process_fetch_result(
            &pool,
            &Uuid::parse_str(&cid).unwrap(),
            "greenhouse",
            &result,
            None,
        )
        .await
        .unwrap();

        assert_eq!(outcome.new_jobs, 1);
        let row = sqlx::query("SELECT state FROM job_deliveries")
            .fetch_one(&pool)
            .await
            .unwrap();
        let state: String = row.get("state");
        assert_eq!(state, "new");
    }

    #[tokio::test]
    async fn incomplete_fetch_does_not_close_existing_jobs() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();
        let company_uuid = Uuid::parse_str(&cid).unwrap();

        // First complete sync with jobs A and B
        let result1 = FetchResult {
            jobs: vec![make_job("A", company_uuid), make_job("B", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(2),
            fetched_count: 2,
            is_complete: true,
        };
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result1, None)
            .await
            .unwrap();

        // HTTP 429 on page 3: incomplete fetch returns only job A
        let result2 = FetchResult {
            jobs: vec![make_job("A", company_uuid)],
            pages_expected: Some(3),
            pages_succeeded: 2,
            total_reported: Some(50),
            fetched_count: 1,
            is_complete: false,
        };
        let outcome = process_fetch_result(&pool, &company_uuid, "greenhouse", &result2, None)
            .await
            .unwrap();

        assert!(outcome.skipped_incomplete);
        assert_eq!(outcome.possibly_closed_jobs, 0);

        // Job B must still be open
        let row = sqlx::query(
            "SELECT jd.state FROM job_deliveries jd JOIN jobs j ON j.id = jd.job_id WHERE j.external_id = 'B'"
        ).fetch_one(&pool).await.unwrap();
        let state: String = row.get("state");
        assert!(state == "new" || state == "all_open");
    }

    #[tokio::test]
    async fn repeated_syncs_do_not_duplicate_new_view() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();
        let company_uuid = Uuid::parse_str(&cid).unwrap();

        let result = FetchResult {
            jobs: vec![make_job("ext-dup", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };

        // Sync same job 3 times
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result, None)
            .await
            .unwrap();
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result, None)
            .await
            .unwrap();
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result, None)
            .await
            .unwrap();

        let count: i64 = sqlx::query("SELECT COUNT(*) as cnt FROM job_deliveries")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("cnt");
        assert_eq!(count, 1);

        let job_count: i64 = sqlx::query("SELECT COUNT(*) as cnt FROM jobs")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("cnt");
        assert_eq!(job_count, 1);
    }

    #[tokio::test]
    async fn complete_sync_omitting_job_marks_it_closed() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();
        let company_uuid = Uuid::parse_str(&cid).unwrap();

        // Initial: jobs A, B
        let result1 = FetchResult {
            jobs: vec![make_job("A", company_uuid), make_job("B", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(2),
            fetched_count: 2,
            is_complete: true,
        };
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result1, None)
            .await
            .unwrap();

        // Second complete sync: only A
        let result2 = FetchResult {
            jobs: vec![make_job("A", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };
        let outcome = process_fetch_result(&pool, &company_uuid, "greenhouse", &result2, None)
            .await
            .unwrap();

        assert_eq!(outcome.possibly_closed_jobs, 1);
        let row = sqlx::query(
            "SELECT jd.state FROM job_deliveries jd JOIN jobs j ON j.id = jd.job_id WHERE j.external_id = 'B'"
        ).fetch_one(&pool).await.unwrap();
        let state: String = row.get("state");
        assert_eq!(state, "closed");
    }

    #[tokio::test]
    async fn closed_job_reopens_when_seen_again() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();
        let company_uuid = Uuid::parse_str(&cid).unwrap();

        // Initial: job A
        let result1 = FetchResult {
            jobs: vec![make_job("A", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result1, None)
            .await
            .unwrap();

        // Close A
        let result2 = FetchResult {
            jobs: vec![],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(0),
            fetched_count: 0,
            is_complete: true,
        };
        let outcome2 = process_fetch_result(&pool, &company_uuid, "greenhouse", &result2, None)
            .await
            .unwrap();
        assert_eq!(
            outcome2.possibly_closed_jobs, 1,
            "job A should have been closed after complete empty sync"
        );

        // Verify state is closed before attempting reopen
        let row = sqlx::query(
            "SELECT jd.state, jd.identity_key FROM job_deliveries jd JOIN jobs j ON j.id = jd.job_id WHERE j.external_id = 'A'"
        ).fetch_one(&pool).await.unwrap();
        let state_before: String = row.get("state");
        assert_eq!(
            state_before, "closed",
            "job A delivery must be closed before reopen test"
        );

        // A reappears
        let result3 = FetchResult {
            jobs: vec![make_job("A", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };
        let outcome = process_fetch_result(&pool, &company_uuid, "greenhouse", &result3, None)
            .await
            .unwrap();
        assert_eq!(outcome.reopened_jobs, 1);

        let row = sqlx::query(
            "SELECT jd.state FROM job_deliveries jd JOIN jobs j ON j.id = jd.job_id WHERE j.external_id = 'A'"
        ).fetch_one(&pool).await.unwrap();
        let state: String = row.get("state");
        assert_eq!(state, "reopened");
    }

    #[tokio::test]
    async fn mark_delivered_is_idempotent() {
        let pool = test_pool().await;
        let cid = db::repo::ensure_company(&pool, "TestCo", "greenhouse", "https://example.com")
            .await
            .unwrap();
        let company_uuid = Uuid::parse_str(&cid).unwrap();

        let result = FetchResult {
            jobs: vec![make_job("ext-1", company_uuid)],
            pages_expected: Some(1),
            pages_succeeded: 1,
            total_reported: Some(1),
            fetched_count: 1,
            is_complete: true,
        };
        process_fetch_result(&pool, &company_uuid, "greenhouse", &result, None)
            .await
            .unwrap();

        let d_id: String = sqlx::query("SELECT id FROM job_deliveries")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("id");

        mark_delivered(&pool, &d_id).await.unwrap();
        mark_delivered(&pool, &d_id).await.unwrap();
        mark_delivered(&pool, &d_id).await.unwrap();

        let state: String = sqlx::query("SELECT state FROM job_deliveries WHERE id = ?")
            .bind(&d_id)
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("state");
        assert_eq!(state, "all_open");
    }
}
