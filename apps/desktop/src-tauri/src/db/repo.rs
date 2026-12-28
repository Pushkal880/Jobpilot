use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone)]
pub struct UserRow {
    pub id: String,
    pub display_name: Option<String>,
    pub password_hash: String,
}

#[derive(Debug, Clone)]
pub struct VaultMetadataRow {
    pub id: String,
    pub user_id: String,
    pub kek_salt: Vec<u8>,
    pub dek_wrap_nonce: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct CredentialMetaRow {
    pub id: String,
    pub company_id: String,
    pub company_name: String,
    pub canonical_tenant_origin: String,
    pub allowed_sso_origins_json: String,
    pub last_result: String,
    pub updated_at: String,
}

/// v1 is single-user: returns the sole `local_users` row, if sign-up has happened.
pub async fn get_user(pool: &SqlitePool) -> Result<Option<UserRow>, sqlx::Error> {
    let row = sqlx::query("SELECT id, display_name, password_hash FROM local_users LIMIT 1")
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| UserRow {
        id: r.get("id"),
        display_name: r.get("display_name"),
        password_hash: r.get("password_hash"),
    }))
}

pub async fn create_user(
    pool: &SqlitePool,
    id: &str,
    password_hash: &str,
    display_name: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO local_users (id, display_name, password_hash) VALUES (?, ?, ?)")
        .bind(id)
        .bind(display_name)
        .bind(password_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_vault_metadata(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<VaultMetadataRow>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, user_id, kek_salt, dek_wrap_nonce FROM vault_metadata WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| VaultMetadataRow {
        id: r.get("id"),
        user_id: r.get("user_id"),
        kek_salt: r.get("kek_salt"),
        dek_wrap_nonce: r.get("dek_wrap_nonce"),
    }))
}

pub async fn create_vault_metadata(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    kek_salt: &[u8],
    dek_wrap_nonce: &[u8],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO vault_metadata (id, user_id, kek_salt, dek_wrap_nonce) VALUES (?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(kek_salt)
    .bind(dek_wrap_nonce)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_vault_metadata_salt_nonce(
    pool: &SqlitePool,
    user_id: &str,
    kek_salt: &[u8],
    dek_wrap_nonce: &[u8],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE vault_metadata SET kek_salt = ?, dek_wrap_nonce = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE user_id = ?",
    )
    .bind(kek_salt)
    .bind(dek_wrap_nonce)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_profile_json(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query("SELECT profile_json FROM candidate_profiles WHERE user_id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.get("profile_json")))
}

pub async fn upsert_profile_json(
    pool: &SqlitePool,
    user_id: &str,
    profile_json: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO candidate_profiles (id, user_id, profile_json) VALUES (?, ?, ?) \
         ON CONFLICT(user_id) DO UPDATE SET profile_json = excluded.profile_json, \
         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(user_id)
    .bind(profile_json)
    .execute(pool)
    .await?;
    Ok(())
}

/// Find a company by exact name, or create it with the given ATS/origin and return its id.
pub async fn ensure_company(
    pool: &SqlitePool,
    name: &str,
    ats_kind: &str,
    canonical_careers_origin: &str,
) -> Result<String, sqlx::Error> {
    if let Some(row) = sqlx::query("SELECT id FROM companies WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await?
    {
        return Ok(row.get("id"));
    }
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO companies (id, name, ats_kind, canonical_careers_origin) VALUES (?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(name)
    .bind(ats_kind)
    .bind(canonical_careers_origin)
    .execute(pool)
    .await?;
    Ok(id)
}

pub async fn list_credentials(pool: &SqlitePool) -> Result<Vec<CredentialMetaRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT wc.id, wc.company_id, c.name AS company_name, wc.canonical_tenant_origin, \
                wc.allowed_sso_origins_json, wc.last_result, wc.updated_at \
         FROM workday_credentials wc JOIN companies c ON c.id = wc.company_id \
         ORDER BY wc.updated_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| CredentialMetaRow {
            id: r.get("id"),
            company_id: r.get("company_id"),
            company_name: r.get("company_name"),
            canonical_tenant_origin: r.get("canonical_tenant_origin"),
            allowed_sso_origins_json: r.get("allowed_sso_origins_json"),
            last_result: r.get("last_result"),
            updated_at: r.get("updated_at"),
        })
        .collect())
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_credential(
    pool: &SqlitePool,
    id: &str,
    company_id: &str,
    encrypted_username: &[u8],
    encrypted_password: &[u8],
    nonce: &[u8],
    aad_hash: &str,
    canonical_tenant_origin: &str,
    allowed_sso_origins_json: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workday_credentials \
            (id, company_id, encrypted_username, encrypted_password, nonce, aad_hash, canonical_tenant_origin, allowed_sso_origins_json) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET \
            encrypted_username = excluded.encrypted_username, \
            encrypted_password = excluded.encrypted_password, \
            nonce = excluded.nonce, \
            aad_hash = excluded.aad_hash, \
            canonical_tenant_origin = excluded.canonical_tenant_origin, \
            allowed_sso_origins_json = excluded.allowed_sso_origins_json, \
            updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(id)
    .bind(company_id)
    .bind(encrypted_username)
    .bind(encrypted_password)
    .bind(nonce)
    .bind(aad_hash)
    .bind(canonical_tenant_origin)
    .bind(allowed_sso_origins_json)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_credential(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM workday_credentials WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ApplicationRow {
    pub id: String,
    pub job_id: String,
    pub status: String,
    pub resume_variant_id: Option<String>,
    pub context_pack_json: String,
    pub verified_host: Option<String>,
    pub host_status: String,
}

fn row_to_application(r: sqlx::sqlite::SqliteRow) -> ApplicationRow {
    ApplicationRow {
        id: r.get("id"),
        job_id: r.get("job_id"),
        status: r.get("status"),
        resume_variant_id: r.get("resume_variant_id"),
        context_pack_json: r.get("context_pack_json"),
        verified_host: r.get("verified_host"),
        host_status: r.get("host_status"),
    }
}

/// Creates or updates the single application record for `job_id` (one active
/// application per job — see the unique index on `applications.job_id`), recording the
/// resume variant and Context Pack selected when the Review Dock session was opened.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_application(
    pool: &SqlitePool,
    id: &str,
    job_id: &str,
    resume_variant_id: Option<&str>,
    context_pack_json: &str,
    verified_host: &str,
    host_status: &str,
) -> Result<ApplicationRow, sqlx::Error> {
    sqlx::query(
        "INSERT INTO applications \
            (id, job_id, status, resume_variant_id, context_pack_json, verified_host, host_status) \
         VALUES (?, ?, 'in_progress', ?, ?, ?, ?) \
         ON CONFLICT(job_id) DO UPDATE SET \
            resume_variant_id = excluded.resume_variant_id, \
            context_pack_json = excluded.context_pack_json, \
            verified_host = excluded.verified_host, \
            host_status = excluded.host_status, \
            updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(id)
    .bind(job_id)
    .bind(resume_variant_id)
    .bind(context_pack_json)
    .bind(verified_host)
    .bind(host_status)
    .execute(pool)
    .await?;

    get_application_by_job_id(pool, job_id)
        .await?
        .ok_or_else(|| sqlx::Error::RowNotFound)
}

pub async fn get_application_by_job_id(
    pool: &SqlitePool,
    job_id: &str,
) -> Result<Option<ApplicationRow>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, job_id, status, resume_variant_id, context_pack_json, verified_host, host_status \
         FROM applications WHERE job_id = ?",
    )
    .bind(job_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_application))
}

pub async fn get_application_by_id(
    pool: &SqlitePool,
    application_id: &str,
) -> Result<Option<ApplicationRow>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, job_id, status, resume_variant_id, context_pack_json, verified_host, host_status \
         FROM applications WHERE id = ?",
    )
    .bind(application_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(row_to_application))
}

pub async fn update_application_status(
    pool: &SqlitePool,
    application_id: &str,
    new_status: &str,
) -> Result<(), sqlx::Error> {
    let applied_at_clause = if new_status == "submitted" {
        ", applied_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')"
    } else {
        ""
    };
    let sql = format!(
        "UPDATE applications SET status = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'){applied_at_clause} WHERE id = ?"
    );
    sqlx::query(&sql)
        .bind(new_status)
        .bind(application_id)
        .execute(pool)
        .await?;
    Ok(())
}
