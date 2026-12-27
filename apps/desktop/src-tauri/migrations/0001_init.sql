-- JobPilot initial schema.
-- Timestamps are stored as ISO-8601 UTC strings. All ids are UUID (v4) text.

CREATE TABLE local_users (
    id TEXT PRIMARY KEY,
    display_name TEXT,
    password_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE vault_metadata (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES local_users(id) ON DELETE CASCADE,
    kek_salt BLOB NOT NULL,
    dek_wrap_nonce BLOB NOT NULL,
    vault_version INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE UNIQUE INDEX idx_vault_metadata_user_id ON vault_metadata(user_id);

CREATE TABLE companies (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    ats_kind TEXT NOT NULL,
    canonical_careers_origin TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE workday_credentials (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    encrypted_username BLOB NOT NULL,
    encrypted_password BLOB NOT NULL,
    nonce BLOB NOT NULL,
    aad_hash TEXT NOT NULL,
    canonical_tenant_origin TEXT NOT NULL,
    allowed_sso_origins_json TEXT NOT NULL DEFAULT '[]',
    last_result TEXT NOT NULL DEFAULT 'never_used'
        CHECK (last_result IN (
            'never_used', 'success', 'mfa_required',
            'account_unregistered_or_invalid', 'origin_blocked', 'failed'
        )),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX idx_workday_credentials_company_id ON workday_credentials(company_id);

CREATE TABLE candidate_profiles (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES local_users(id) ON DELETE CASCADE,
    schema_version INTEGER NOT NULL DEFAULT 1,
    profile_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE UNIQUE INDEX idx_candidate_profiles_user_id ON candidate_profiles(user_id);

CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    source_ats TEXT NOT NULL,
    external_id TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    location TEXT,
    remote INTEGER NOT NULL DEFAULT 0,
    employment_type TEXT,
    apply_url TEXT NOT NULL,
    source_url TEXT NOT NULL,
    officiality TEXT NOT NULL DEFAULT 'unverified'
        CHECK (officiality IN ('official', 'unverified', 'blocked')),
    posted_at TEXT,
    first_seen_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    last_seen_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (company_id, source_ats, external_id)
);
CREATE INDEX idx_jobs_company_id ON jobs(company_id);
CREATE INDEX idx_jobs_last_seen_at ON jobs(last_seen_at);

CREATE TABLE job_deliveries (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    identity_key TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'new'
        CHECK (state IN ('new', 'reopened', 'all_open', 'saved', 'applied', 'closed')),
    match_score REAL,
    match_reasons_json TEXT NOT NULL DEFAULT '[]',
    delivered_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    last_seen_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE UNIQUE INDEX idx_job_deliveries_identity_key ON job_deliveries(identity_key);
CREATE INDEX idx_job_deliveries_job_id ON job_deliveries(job_id);
CREATE INDEX idx_job_deliveries_state ON job_deliveries(state);
CREATE INDEX idx_job_deliveries_last_seen_at ON job_deliveries(last_seen_at);

CREATE TABLE applications (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'draft',
    applied_at TEXT,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX idx_applications_job_id ON applications(job_id);

-- Event type, timestamp, and a redacted metadata blob only. Never field values,
-- credentials, tokens, or resume text.
CREATE TABLE audit_events (
    id TEXT PRIMARY KEY,
    event_type TEXT NOT NULL,
    occurred_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL,
    application_id TEXT REFERENCES applications(id) ON DELETE SET NULL,
    redacted_metadata_json TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX idx_audit_events_job_id ON audit_events(job_id);
CREATE INDEX idx_audit_events_application_id ON audit_events(application_id);
