// TypeScript mirrors of the Rust `serde` structs exchanged over Tauri IPC.
// Keep these in sync with crates/job-core/src/models/* and apps/desktop/src-tauri/src/commands/*.

/** Mirrors `job_core::security::redaction::CoreError`'s snake_case serialization. */
export type CoreErrorCode = "invalid_input" | "origin_blocked" | "crypto_failure" | "locked";

export function isCoreErrorCode(value: unknown): value is CoreErrorCode {
  return (
    value === "invalid_input" ||
    value === "origin_blocked" ||
    value === "crypto_failure" ||
    value === "locked"
  );
}

/** Mirrors `commands::auth::AuthStatus`. */
export interface AuthStatus {
  state: "first_run" | "sign_up" | "locked" | "unlocked";
  has_user: boolean;
}

// --- Profile models (crates/job-core/src/models/profile.rs) ---

export type ReviewStatus = "needs_review" | "confirmed";

export interface Education {
  id: string;
  institution: string;
  degree: string;
  field_of_study: string | null;
  start_date: string | null;
  end_date: string | null;
  gpa: string | null;
  review_status: ReviewStatus;
}

export interface Experience {
  id: string;
  company: string;
  title: string;
  location: string | null;
  start_date: string | null;
  end_date: string | null;
  is_current: boolean;
  bullet_points: string[];
  review_status: ReviewStatus;
}

export interface Project {
  id: string;
  name: string;
  description: string;
  technologies: string[];
  url: string | null;
  review_status: ReviewStatus;
}

export interface WorkAuthorization {
  requires_sponsorship: boolean;
  authorized_countries: string[];
  visa_status: string | null;
  review_status: ReviewStatus;
}

export interface JobPreferences {
  desired_titles: string[];
  desired_locations: string[];
  remote_ok: boolean;
  excluded_locations: string[];
  excluded_companies: string[];
  min_salary: number | null;
}

export interface AnswerBankItem {
  id: string;
  question_pattern: string;
  answer: string;
  tags: string[];
}

export interface DocumentRef {
  id: string;
  label: string;
  file_path: string;
  is_default: boolean;
}

/** Mirrors `CandidateProfile`. Note: `phone` is never serialized by the Rust side. */
export interface CandidateProfile {
  id: string;
  full_name: string;
  email: string;
  education: Education[];
  experience: Experience[];
  projects: Project[];
  preferences: JobPreferences;
  work_authorization: WorkAuthorization;
  answer_bank: AnswerBankItem[];
  resume_variants: DocumentRef[];
  updated_at: string;
}

// --- Resume extraction preview (resume/pdf_parser.rs) ---

export interface ExtractedCandidate {
  value: string;
  needs_review: boolean;
}

export interface ResumeExtractionPreview {
  emails: ExtractedCandidate[];
  phones: ExtractedCandidate[];
  links: ExtractedCandidate[];
  skills: ExtractedCandidate[];
  raw_text: string;
}

// --- Vault (commands::vault) ---

export interface CredentialMetadata {
  id: string;
  company_id: string;
  company_name: string;
  canonical_tenant_origin: string;
  allowed_sso_origins: string[];
  last_result: string;
  updated_at: string;
}

export interface UpsertCredentialInput {
  credential_id: string | null;
  company_name: string;
  canonical_tenant_origin: string;
  allowed_sso_origins: string[];
  username: string;
  password: string;
}

// --- Companies & Jobs (commands::jobs) ---

export interface CompanyListItem {
  id: string;
  name: string;
  ats_kind: string;
  canonical_careers_origin: string;
  enabled: boolean;
}

export interface JobListItem {
  job_id: string;
  delivery_id: string;
  company_name: string;
  title: string;
  description: string;
  location: string | null;
  remote: boolean;
  employment_type: string | null;
  apply_url: string;
  source_url: string;
  officiality: string;
  state: string;
  match_score: number | null;
  match_reasons: string[];
  first_seen_at: string;
  last_seen_at: string;
}

export interface SyncResultDto {
  company_name: string;
  success: boolean;
  new_jobs: number;
  updated_jobs: number;
  reopened_jobs: number;
  error: string | null;
}

// --- Review Dock (commands::dock) ---

/** Mirrors `commands::dock::ContextPackInput`: ids only, never resolved field values. */
export interface ContextPackInput {
  selected_experience_ids: string[];
  selected_project_ids: string[];
  selected_answer_ids: string[];
  free_text_notes: string | null;
}

export type HostStatus = "verified_before_open" | "user_confirmed_unverified";

export interface DockSessionInfo {
  application_id: string;
  job_id: string;
  job_title: string;
  company_name: string;
  source_ats: string;
  verified_host: string;
  host_status: HostStatus;
  resume_variant_id: string | null;
  context_pack: ContextPackInput;
  application_status: string;
}

export interface OpenDockResult {
  opened: boolean;
  needs_confirmation: boolean;
  pending_host: string | null;
  session: DockSessionInfo | null;
}

// --- Companion (commands::companion) ---

export interface CompanionStatus {
  configured: boolean;
  connected: boolean;
  extension_id: string | null;
  pending_confirmation: boolean;
}

export const APPLICATION_STATUSES = [
  "in_progress",
  "submitted",
  "interviewing",
  "offer",
  "rejected",
  "withdrawn",
] as const;
export type ApplicationStatus = (typeof APPLICATION_STATUSES)[number];

// --- Field Scanning (Phase 4) ---

export interface BoundingBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ScannedField {
  stable_id: string;
  label: string;
  field_type: string;
  data_automation_id: string | null;
  aria_role: string | null;
  current_value: string;
  bounding_box: BoundingBox | null;
  is_sensitive: boolean;
  is_file_input: boolean;
  is_submit: boolean;
}

export interface ScanResult {
  kind: "scan_result";
  scan_request_id: string;
  page_origin: string;
  page_url: string;
  provider: string;
  step_label: string | null;
  fields: ScannedField[];
}

export interface FieldWriteResult {
  kind: "field_write_result";
  stable_id: string;
  success: boolean;
  final_value: string;
  error: string | null;
}

export interface FieldRevertResult {
  kind: "field_revert_result";
  stable_id: string;
  success: boolean;
  error: string | null;
}

export type InboundCompanionMessage = ScanResult | FieldWriteResult | FieldRevertResult;

export function parseCompanionMessage(json: string): InboundCompanionMessage | null {
  try {
    const obj = JSON.parse(json);
    if (typeof obj !== "object" || obj === null || typeof obj.kind !== "string") return null;
    if (obj.kind === "scan_result") {
      if (
        typeof obj.scan_request_id !== "string" ||
        typeof obj.page_origin !== "string" ||
        typeof obj.page_url !== "string" ||
        typeof obj.provider !== "string" ||
        !Array.isArray(obj.fields)
      ) return null;
      return obj as ScanResult;
    }
    if (obj.kind === "field_write_result") {
      if (typeof obj.stable_id !== "string" || typeof obj.success !== "boolean") return null;
      return obj as FieldWriteResult;
    }
    if (obj.kind === "field_revert_result") {
      if (typeof obj.stable_id !== "string" || typeof obj.success !== "boolean") return null;
      return obj as FieldRevertResult;
    }
    return null;
  } catch {
    return null;
  }
}
