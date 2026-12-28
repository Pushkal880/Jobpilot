use crate::models::job::NormalizedJob;
use crate::models::profile::CandidateProfile;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const W_SKILLS: f64 = 0.35;
const W_ROLE: f64 = 0.20;
const W_LEVEL: f64 = 0.15;
const W_LOCATION: f64 = 0.10;
const W_TYPE: f64 = 0.10;
const W_OFFICIAL: f64 = 0.05;
const W_RECENCY: f64 = 0.05;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AliasMap {
    pub skills: HashMap<String, String>,
    pub role_families: HashMap<String, String>,
}

static ALIASES_JSON: &str = include_str!("aliases.json");

fn load_aliases() -> AliasMap {
    serde_json::from_str(ALIASES_JSON).expect("aliases.json must be valid")
}

fn normalize_token(s: &str) -> String {
    s.trim().to_lowercase()
}

fn resolve_skill(token: &str, aliases: &HashMap<String, String>) -> String {
    let norm = normalize_token(token);
    aliases.get(&norm).cloned().unwrap_or(norm)
}

fn resolve_role_family(title: &str, aliases: &HashMap<String, String>) -> Option<String> {
    let lower = title.trim().to_lowercase();
    if let Some(family) = aliases.get(&lower) {
        return Some(family.clone());
    }
    for (pattern, family) in aliases {
        if lower.contains(pattern) {
            return Some(family.clone());
        }
    }
    None
}

fn extract_skills_from_text(text: &str, aliases: &HashMap<String, String>) -> HashSet<String> {
    let mut found = HashSet::new();
    let lower = text.to_lowercase();
    for (alias, canonical) in aliases {
        let pattern = &alias.to_lowercase();
        if word_boundary_match(&lower, pattern) {
            found.insert(canonical.clone());
        }
    }
    found
}

fn word_boundary_match(haystack: &str, needle: &str) -> bool {
    if let Some(pos) = haystack.find(needle) {
        let before_ok = pos == 0 || !haystack.as_bytes()[pos - 1].is_ascii_alphanumeric();
        let end = pos + needle.len();
        let after_ok = end >= haystack.len() || !haystack.as_bytes()[end].is_ascii_alphanumeric();
        before_ok && after_ok
    } else {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelBand {
    Intern,
    NewGrad,
    Junior,
    Mid,
    Senior,
    Staff,
    Principal,
    Director,
    Vp,
    Unknown,
}

fn detect_level(title: &str) -> LevelBand {
    let lower = title.to_lowercase();
    if lower.contains("intern") {
        return LevelBand::Intern;
    }
    if lower.contains("new grad")
        || lower.contains("new-grad")
        || lower.contains("entry level")
        || lower.contains("entry-level")
    {
        return LevelBand::NewGrad;
    }
    if lower.contains("junior") || lower.contains("jr.") || lower.contains("jr ") {
        return LevelBand::Junior;
    }
    if lower.contains("principal") {
        return LevelBand::Principal;
    }
    if lower.contains("staff") {
        return LevelBand::Staff;
    }
    if lower.contains("senior") || lower.contains("sr.") || lower.contains("sr ") {
        return LevelBand::Senior;
    }
    if lower.contains("director") {
        return LevelBand::Director;
    }
    if lower.contains("vp ") || lower.contains("vice president") {
        return LevelBand::Vp;
    }
    if lower.contains("ii") || lower.contains("iii") || lower.contains(" 2") || lower.contains(" 3")
    {
        return LevelBand::Mid;
    }
    LevelBand::Unknown
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchBreakdown {
    pub total_score: f64,
    pub skills_score: f64,
    pub role_score: f64,
    pub level_score: f64,
    pub location_score: f64,
    pub type_score: f64,
    pub official_score: f64,
    pub recency_score: f64,
    pub penalties: f64,
    pub matched_skills: Vec<String>,
    pub missing_skills: Vec<String>,
    pub role_family: Option<String>,
    pub detected_level: LevelBand,
    pub is_stretch_role: bool,
    pub match_reasons: Vec<String>,
    pub recommended_resume_variant: Option<String>,
}

fn score_skills(
    job_skills: &HashSet<String>,
    profile_skills: &HashSet<String>,
) -> (f64, Vec<String>, Vec<String>) {
    if job_skills.is_empty() {
        return (0.5, vec![], vec![]);
    }
    let matched: Vec<String> = job_skills.intersection(profile_skills).cloned().collect();
    let missing: Vec<String> = job_skills.difference(profile_skills).cloned().collect();
    let ratio = matched.len() as f64 / job_skills.len() as f64;
    (ratio, matched, missing)
}

fn score_role(
    job_role_family: &Option<String>,
    desired_titles: &[String],
    aliases: &HashMap<String, String>,
) -> f64 {
    let job_family = match job_role_family {
        Some(f) => f,
        None => return 0.3,
    };
    for title in desired_titles {
        let desired_family = resolve_role_family(title, aliases);
        if let Some(ref df) = desired_family {
            if df == job_family {
                return 1.0;
            }
        }
        if normalize_token(title) == normalize_token(job_family) {
            return 1.0;
        }
    }
    0.2
}

fn score_level(detected: &LevelBand, is_new_grad_seeking: bool) -> (f64, bool) {
    match detected {
        LevelBand::Intern if is_new_grad_seeking => (0.7, true),
        LevelBand::NewGrad if is_new_grad_seeking => (1.0, false),
        LevelBand::Junior if is_new_grad_seeking => (0.9, false),
        LevelBand::Mid if is_new_grad_seeking => (0.5, true),
        LevelBand::Senior
        | LevelBand::Staff
        | LevelBand::Principal
        | LevelBand::Director
        | LevelBand::Vp
            if is_new_grad_seeking =>
        {
            (0.0, false)
        }
        LevelBand::Unknown => (0.5, false),
        _ => (0.6, false),
    }
}

fn score_location(
    job_location: &Option<String>,
    job_remote: bool,
    desired_locations: &[String],
    excluded_locations: &[String],
    remote_ok: bool,
) -> (f64, f64) {
    if job_remote && remote_ok {
        return (1.0, 0.0);
    }
    let loc = match job_location {
        Some(l) => l.to_lowercase(),
        None => return (0.3, 0.0),
    };
    for excl in excluded_locations {
        if loc.contains(&excl.to_lowercase()) {
            return (0.0, 0.3);
        }
    }
    for desired in desired_locations {
        if loc.contains(&desired.to_lowercase()) {
            return (1.0, 0.0);
        }
    }
    (0.3, 0.0)
}

fn score_type(employment_type: &Option<String>) -> f64 {
    match employment_type.as_deref() {
        Some(t) => {
            let lower = t.to_lowercase();
            if lower.contains("full") {
                1.0
            } else if lower.contains("contract") {
                0.6
            } else if lower.contains("intern") {
                0.8
            } else if lower.contains("part") {
                0.4
            } else {
                0.5
            }
        }
        None => 0.5,
    }
}

fn score_official(job: &NormalizedJob) -> f64 {
    use crate::models::job::OfficialityStatus;
    match job.officiality {
        OfficialityStatus::Official => 1.0,
        OfficialityStatus::Unverified => 0.3,
        OfficialityStatus::Blocked => 0.0,
    }
}

fn score_recency(job: &NormalizedJob) -> f64 {
    let age_days = (chrono::Utc::now() - job.first_seen_at).num_days();
    if age_days <= 1 {
        1.0
    } else if age_days <= 3 {
        0.8
    } else if age_days <= 7 {
        0.6
    } else if age_days <= 14 {
        0.4
    } else if age_days <= 30 {
        0.2
    } else {
        0.1
    }
}

fn citizenship_penalty(job: &NormalizedJob, profile: &CandidateProfile) -> f64 {
    if profile.work_authorization.requires_sponsorship {
        let desc_lower = job.description.to_lowercase();
        if desc_lower.contains("no sponsorship")
            || desc_lower.contains("must be authorized to work")
            || desc_lower.contains("us citizen")
            || desc_lower.contains("security clearance")
        {
            return 0.4;
        }
    }
    0.0
}

fn recommend_resume_variant(
    job_skills: &HashSet<String>,
    profile: &CandidateProfile,
) -> Option<String> {
    if profile.resume_variants.is_empty() {
        return None;
    }
    if profile.resume_variants.len() == 1 {
        return Some(profile.resume_variants[0].label.clone());
    }
    for variant in &profile.resume_variants {
        let label_lower = variant.label.to_lowercase();
        for skill in job_skills {
            if label_lower.contains(&skill.to_lowercase()) {
                return Some(variant.label.clone());
            }
        }
    }
    profile
        .resume_variants
        .iter()
        .find(|v| v.is_default)
        .or(profile.resume_variants.first())
        .map(|v| v.label.clone())
}

pub fn score_job(job: &NormalizedJob, profile: &CandidateProfile) -> MatchBreakdown {
    let aliases = load_aliases();

    let profile_skills: HashSet<String> = profile
        .preferences
        .desired_titles
        .iter()
        .chain(
            profile
                .experience
                .iter()
                .flat_map(|e| e.bullet_points.iter()),
        )
        .chain(profile.projects.iter().flat_map(|p| p.technologies.iter()))
        .flat_map(|text| {
            text.split(|c: char| !c.is_alphanumeric() && c != '.' && c != '#' && c != '+')
                .map(|t| resolve_skill(t, &aliases.skills))
                .collect::<Vec<_>>()
        })
        .collect();

    let job_text = format!("{} {}", job.title, job.description);
    let job_skills = extract_skills_from_text(&job_text, &aliases.skills);

    let (skills_raw, matched_skills, missing_skills) = score_skills(&job_skills, &profile_skills);
    let role_family = resolve_role_family(&job.title, &aliases.role_families);
    let role_raw = score_role(
        &role_family,
        &profile.preferences.desired_titles,
        &aliases.role_families,
    );
    let detected_level = detect_level(&job.title);
    let is_new_grad_seeking = profile.preferences.desired_titles.iter().any(|t| {
        let l = t.to_lowercase();
        l.contains("new grad")
            || l.contains("entry")
            || l.contains("junior")
            || l.contains("intern")
    });
    let (level_raw, is_stretch) = score_level(&detected_level, is_new_grad_seeking);

    let (location_raw, location_penalty) = score_location(
        &job.location,
        job.remote,
        &profile.preferences.desired_locations,
        &profile.preferences.excluded_locations,
        profile.preferences.remote_ok,
    );
    let type_raw = score_type(&job.employment_type);
    let official_raw = score_official(job);
    let recency_raw = score_recency(job);

    let citizenship_pen = citizenship_penalty(job, profile);
    let total_penalties = location_penalty + citizenship_pen;

    let total = (W_SKILLS * skills_raw
        + W_ROLE * role_raw
        + W_LEVEL * level_raw
        + W_LOCATION * location_raw
        + W_TYPE * type_raw
        + W_OFFICIAL * official_raw
        + W_RECENCY * recency_raw
        - total_penalties)
        .clamp(0.0, 1.0);

    let mut reasons = Vec::new();
    if !matched_skills.is_empty() {
        reasons.push(format!("Matched skills: {}", matched_skills.join(", ")));
    }
    if !missing_skills.is_empty() {
        reasons.push(format!("Missing skills: {}", missing_skills.join(", ")));
    }
    if let Some(ref rf) = role_family {
        reasons.push(format!("Role family: {rf}"));
    }
    if is_stretch {
        reasons.push("Stretch role (1-2 YoE above current level)".to_string());
    }
    if location_penalty > 0.0 {
        reasons.push("Location in excluded list".to_string());
    }
    if citizenship_pen > 0.0 {
        reasons.push("Job may require work authorization you don't have".to_string());
    }
    if official_raw == 1.0 {
        reasons.push("Official source verified".to_string());
    }

    let recommended = recommend_resume_variant(&job_skills, profile);

    MatchBreakdown {
        total_score: (total * 1000.0).round() / 1000.0,
        skills_score: skills_raw,
        role_score: role_raw,
        level_score: level_raw,
        location_score: location_raw,
        type_score: type_raw,
        official_score: official_raw,
        recency_score: recency_raw,
        penalties: total_penalties,
        matched_skills,
        missing_skills,
        role_family,
        detected_level,
        is_stretch_role: is_stretch,
        match_reasons: reasons,
        recommended_resume_variant: recommended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::job::{AtsKind, OfficialityStatus};
    use crate::models::profile::{
        CandidateProfile, DocumentRef, Experience, JobPreferences, ReviewStatus, WorkAuthorization,
    };
    use chrono::Utc;
    use uuid::Uuid;

    fn test_profile() -> CandidateProfile {
        CandidateProfile {
            id: Uuid::new_v4(),
            full_name: "Test User".into(),
            email: "test@example.com".into(),
            phone: None,
            education: vec![],
            experience: vec![Experience {
                id: Uuid::new_v4(),
                company: "Acme Corp".into(),
                title: "Software Engineer".into(),
                location: Some("Remote".into()),
                start_date: None,
                end_date: None,
                is_current: true,
                bullet_points: vec![
                    "Built microservices with Rust and Python".into(),
                    "Deployed Kubernetes clusters on AWS".into(),
                    "React frontend development".into(),
                ],
                review_status: ReviewStatus::Confirmed,
            }],
            projects: vec![],
            preferences: JobPreferences {
                desired_titles: vec!["Software Engineer".into(), "Backend Engineer".into()],
                desired_locations: vec!["Remote".into(), "San Francisco".into()],
                remote_ok: true,
                excluded_locations: vec!["Antarctica".into()],
                excluded_companies: vec![],
                min_salary: None,
            },
            work_authorization: WorkAuthorization {
                requires_sponsorship: true,
                authorized_countries: vec!["US".into()],
                visa_status: Some("H1B".into()),
                review_status: ReviewStatus::Confirmed,
            },
            answer_bank: vec![],
            resume_variants: vec![
                DocumentRef {
                    id: Uuid::new_v4(),
                    label: "General Resume".into(),
                    file_path: "/resumes/general.pdf".into(),
                    is_default: true,
                },
                DocumentRef {
                    id: Uuid::new_v4(),
                    label: "Rust Backend Resume".into(),
                    file_path: "/resumes/rust.pdf".into(),
                    is_default: false,
                },
            ],
            updated_at: Utc::now(),
        }
    }

    fn test_job(title: &str, description: &str) -> NormalizedJob {
        NormalizedJob {
            id: Uuid::new_v4(),
            company_id: Uuid::new_v4(),
            source_ats: AtsKind::Greenhouse,
            external_id: "ext-1".into(),
            title: title.into(),
            description: description.into(),
            location: Some("Remote".into()),
            remote: true,
            employment_type: Some("Full-time".into()),
            apply_url: "https://example.com/apply".into(),
            source_url: "https://example.com/jobs/1".into(),
            officiality: OfficialityStatus::Official,
            posted_at: Some(Utc::now()),
            first_seen_at: Utc::now(),
            last_seen_at: Utc::now(),
        }
    }

    #[test]
    fn score_breakdown_has_all_components() {
        let profile = test_profile();
        let job = test_job(
            "Software Engineer",
            "We need someone with Rust, Python, and Kubernetes experience.",
        );
        let result = score_job(&job, &profile);

        assert!(result.total_score > 0.0 && result.total_score <= 1.0);
        assert!(result.skills_score >= 0.0);
        assert!(result.role_score >= 0.0);
        assert!(result.level_score >= 0.0);
        assert!(result.location_score >= 0.0);
        assert!(!result.match_reasons.is_empty());
    }

    #[test]
    fn alias_matching_resolves_k8s_to_kubernetes() {
        let aliases = load_aliases();
        assert_eq!(resolve_skill("k8s", &aliases.skills), "kubernetes");
        assert_eq!(resolve_skill("K8S", &aliases.skills), "kubernetes");
        assert_eq!(resolve_skill("js", &aliases.skills), "javascript");
        assert_eq!(resolve_skill("spring", &aliases.skills), "spring boot");
    }

    #[test]
    fn role_family_resolves_sde_and_variants() {
        let aliases = load_aliases();
        assert_eq!(
            resolve_role_family("SDE", &aliases.role_families),
            Some("software engineer".into())
        );
        assert_eq!(
            resolve_role_family("Backend Developer", &aliases.role_families),
            Some("software engineer".into())
        );
        assert_eq!(
            resolve_role_family("ML Engineer", &aliases.role_families),
            Some("machine learning engineer".into())
        );
    }

    #[test]
    fn stretch_role_flagged_for_new_grad_on_mid_level_job() {
        let mut profile = test_profile();
        profile.preferences.desired_titles = vec!["New Grad Software Engineer".into()];
        let job = test_job(
            "Software Engineer II",
            "Mid-level position requiring Python and AWS.",
        );
        let result = score_job(&job, &profile);
        assert!(result.is_stretch_role);
        assert!(result.match_reasons.iter().any(|r| r.contains("Stretch")));
    }

    #[test]
    fn excluded_location_produces_penalty() {
        let profile = test_profile();
        let mut job = test_job("Software Engineer", "Great opportunity in Antarctica.");
        job.location = Some("Antarctica".into());
        job.remote = false;
        let result = score_job(&job, &profile);
        assert!(result.penalties > 0.0);
        assert!(result.match_reasons.iter().any(|r| r.contains("excluded")));
    }

    #[test]
    fn citizenship_penalty_for_no_sponsorship_job() {
        let profile = test_profile();
        let job = test_job(
            "Software Engineer",
            "Must be authorized to work in the US. No sponsorship available.",
        );
        let result = score_job(&job, &profile);
        assert!(result.penalties > 0.0);
        assert!(
            result
                .match_reasons
                .iter()
                .any(|r| r.contains("authorization"))
        );
    }

    #[test]
    fn highly_matching_job_scores_above_low_match() {
        let profile = test_profile();
        let good_job = test_job(
            "Software Engineer",
            "Looking for Rust, Python, Kubernetes, AWS, and React experience.",
        );
        let bad_job = test_job(
            "VP of Marketing",
            "Lead our marketing campaigns. No technical skills needed.",
        );
        let good_score = score_job(&good_job, &profile);
        let bad_score = score_job(&bad_job, &profile);
        assert!(good_score.total_score > bad_score.total_score);
    }

    #[test]
    fn resume_variant_recommendation_picks_matching() {
        let profile = test_profile();
        let job = test_job("Rust Backend Engineer", "Deep Rust experience required.");
        let result = score_job(&job, &profile);
        assert_eq!(
            result.recommended_resume_variant,
            Some("Rust Backend Resume".into())
        );
    }

    #[test]
    fn detect_level_identifies_bands() {
        assert_eq!(detect_level("Senior Software Engineer"), LevelBand::Senior);
        assert_eq!(
            detect_level("Software Engineering Intern"),
            LevelBand::Intern
        );
        assert_eq!(detect_level("Staff Engineer"), LevelBand::Staff);
        assert_eq!(
            detect_level("New Grad Software Engineer"),
            LevelBand::NewGrad
        );
        assert_eq!(detect_level("Software Engineer II"), LevelBand::Mid);
    }
}
