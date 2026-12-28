use job_core::models::job::NormalizedJob;
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use super::adapter::JobSourceAdapter;
use super::ashby::AshbyAdapter;
use super::greenhouse::GreenhouseAdapter;
use super::ledger::{self, LedgerOutcome};
use super::lever::LeverAdapter;
use super::smartrecruiters::SmartRecruitersAdapter;
use super::workday::WorkdayAdapter;

#[derive(Debug, Clone)]
pub struct CompanyEntry {
    pub id: Uuid,
    pub name: String,
    pub ats_kind: String,
    pub canonical_careers_origin: String,
    pub board_token: Option<String>,
}

#[derive(Debug)]
pub struct SyncResult {
    pub company_name: String,
    pub outcome: Result<LedgerOutcome, String>,
}

fn get_adapter(ats: &str) -> Option<Box<dyn JobSourceAdapter>> {
    match ats {
        "greenhouse" => Some(Box::new(GreenhouseAdapter)),
        "lever" => Some(Box::new(LeverAdapter)),
        "ashby" => Some(Box::new(AshbyAdapter)),
        // Matches `AtsKind::SmartRecruiters`'s actual snake_case serialization (and
        // therefore the literal string stored in `companies.ats_kind`) — the previous
        // "smartrecruiters" (no underscore) never matched, so no SmartRecruiters
        // company could ever sync.
        "smart_recruiters" => Some(Box::new(SmartRecruitersAdapter)),
        "workday" => Some(Box::new(WorkdayAdapter)),
        _ => None,
    }
}

pub async fn sync_company(
    pool: &SqlitePool,
    client: &reqwest::Client,
    company: &CompanyEntry,
    match_score_fn: Option<&(dyn Fn(&NormalizedJob) -> (f64, Vec<String>) + Send + Sync)>,
) -> SyncResult {
    let adapter = match get_adapter(&company.ats_kind) {
        Some(a) => a,
        None => {
            return SyncResult {
                company_name: company.name.clone(),
                outcome: Err(format!("No adapter for ATS: {}", company.ats_kind)),
            };
        }
    };

    let fallback_token = company.name.to_lowercase().replace(' ', "");
    let board_token = company.board_token.as_deref().unwrap_or(&fallback_token);

    let base_url = if company.ats_kind == "workday" {
        Some(company.canonical_careers_origin.as_str())
    } else {
        None
    };

    let fetch_result = adapter
        .fetch_jobs(client, company.id, board_token, base_url)
        .await;

    match fetch_result {
        Ok(result) => {
            match ledger::process_fetch_result(
                pool,
                &company.id,
                &company.ats_kind,
                &result,
                match_score_fn,
            )
            .await
            {
                Ok(outcome) => SyncResult {
                    company_name: company.name.clone(),
                    outcome: Ok(outcome),
                },
                Err(e) => SyncResult {
                    company_name: company.name.clone(),
                    outcome: Err(format!("Ledger error: {e}")),
                },
            }
        }
        Err(e) => SyncResult {
            company_name: company.name.clone(),
            outcome: Err(format!("Fetch error: {e}")),
        },
    }
}

pub async fn load_enabled_companies(pool: &SqlitePool) -> Result<Vec<CompanyEntry>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, name, ats_kind, canonical_careers_origin FROM companies WHERE enabled = 1",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let id_str: String = r.get("id");
            CompanyEntry {
                id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::new_v4()),
                name: r.get("name"),
                ats_kind: r.get("ats_kind"),
                canonical_careers_origin: r.get("canonical_careers_origin"),
                board_token: None,
            }
        })
        .collect())
}

pub async fn sync_all_enabled(
    pool: &SqlitePool,
    match_score_fn: Option<&(dyn Fn(&NormalizedJob) -> (f64, Vec<String>) + Send + Sync)>,
) -> Vec<SyncResult> {
    let companies = match load_enabled_companies(pool).await {
        Ok(c) => c,
        Err(e) => {
            return vec![SyncResult {
                company_name: "<all>".into(),
                outcome: Err(format!("Failed to load companies: {e}")),
            }];
        }
    };

    let client = reqwest::Client::builder()
        .user_agent("JobPilot/0.1 (desktop-local)")
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap();

    let mut results = Vec::new();
    for company in &companies {
        let result = sync_company(pool, &client, company, match_score_fn).await;
        results.push(result);
    }
    results
}
