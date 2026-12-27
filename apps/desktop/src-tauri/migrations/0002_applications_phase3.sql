-- Phase 3: bind an application record to the resume variant and Context Pack selected
-- when the Review Dock session was opened, plus the pre-open host verification outcome.
-- One active application per job: the existing non-unique index becomes unique so a
-- dock session can upsert by job_id instead of creating duplicate rows per re-open.

ALTER TABLE applications ADD COLUMN resume_variant_id TEXT;
ALTER TABLE applications ADD COLUMN context_pack_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE applications ADD COLUMN verified_host TEXT;
ALTER TABLE applications ADD COLUMN host_status TEXT NOT NULL DEFAULT 'verified_before_open'
    CHECK (host_status IN ('verified_before_open', 'user_confirmed_unverified'));

DROP INDEX IF EXISTS idx_applications_job_id;
CREATE UNIQUE INDEX idx_applications_job_id ON applications(job_id);
