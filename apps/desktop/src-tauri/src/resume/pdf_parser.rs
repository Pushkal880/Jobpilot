use std::path::Path;

use job_core::security::redaction::CoreError;
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};

/// A single deterministically-extracted candidate value. Every candidate is tagged
/// `needs_review = true`: nothing extracted from a resume is eligible for autofill
/// until a human confirms it in the onboarding wizard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedCandidate {
    pub value: String,
    pub needs_review: bool,
}

impl ExtractedCandidate {
    fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            needs_review: true,
        }
    }
}

/// Preview DTO returned to the UI for review before anything is written to the
/// canonical profile. Mirrors `profile_import_pdf_preview`'s IPC response shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeExtractionPreview {
    pub emails: Vec<ExtractedCandidate>,
    pub phones: Vec<ExtractedCandidate>,
    pub links: Vec<ExtractedCandidate>,
    pub skills: Vec<ExtractedCandidate>,
    pub raw_text: String,
}

/// Load the pdfium library from a known DLL path (bundled as a Tauri resource) and
/// return a ready-to-use [`Pdfium`] instance.
pub fn load_pdfium(dll_path: &Path) -> Result<Pdfium, CoreError> {
    let bindings = Pdfium::bind_to_library(dll_path).map_err(|_| CoreError::CryptoFailure)?;
    Ok(Pdfium::new(bindings))
}

/// Extract text from every page of the local PDF at `pdf_path`, in the layout order
/// pdfium reports, concatenated with blank lines between pages.
pub fn extract_layout_sorted_text(pdfium: &Pdfium, pdf_path: &Path) -> Result<String, CoreError> {
    let document = pdfium
        .load_pdf_from_file(pdf_path, None)
        .map_err(|_| CoreError::InvalidInput)?;

    let mut text = String::new();
    for page in document.pages().iter() {
        let page_text = page.text().map_err(|_| CoreError::InvalidInput)?;
        text.push_str(&page_text.all());
        text.push_str("\n\n");
    }
    Ok(text)
}

const SKILL_KEYWORDS: &[&str] = &[
    "rust",
    "python",
    "java",
    "javascript",
    "typescript",
    "c++",
    "c#",
    "go",
    "golang",
    "react",
    "node.js",
    "nodejs",
    "express",
    "django",
    "flask",
    "spring",
    "spring boot",
    "sql",
    "postgresql",
    "mysql",
    "sqlite",
    "mongodb",
    "redis",
    "docker",
    "kubernetes",
    "k8s",
    "aws",
    "azure",
    "gcp",
    "git",
    "linux",
    "html",
    "css",
    "tailwind",
    "graphql",
    "rest",
    "grpc",
    "tensorflow",
    "pytorch",
    "pandas",
    "numpy",
    "machine learning",
    "tauri",
    "tokio",
    "async",
    "microservices",
    "ci/cd",
    "terraform",
];

/// Parse deterministic contact/link/skill candidates from raw extracted text.
/// Every value found is returned with `needs_review = true` and no inference is made
/// about fields this function cannot see directly in the text (e.g. work authorization).
pub fn parse_resume_candidates(text: &str) -> ResumeExtractionPreview {
    let email_re = regex::Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap();
    let phone_re =
        regex::Regex::new(r"(?:\+\d{1,3}[-.\s]?)?\(?\d{3}\)?[-.\s]?\d{3}[-.\s]?\d{4}").unwrap();
    let url_re =
        regex::Regex::new(r"https?://[^\s,]+|(?:www\.)?(?:linkedin\.com|github\.com)/[^\s,]+")
            .unwrap();

    let emails = dedup_candidates(email_re.find_iter(text).map(|m| m.as_str().to_string()));
    let phones = dedup_candidates(
        phone_re
            .find_iter(text)
            .map(|m| m.as_str().trim().to_string()),
    );
    let links = dedup_candidates(
        url_re
            .find_iter(text)
            .map(|m| m.as_str().trim_end_matches(['.', ',']).to_string()),
    );

    let lower_text = text.to_lowercase();
    let skills = dedup_candidates(
        SKILL_KEYWORDS
            .iter()
            .filter(|kw| lower_text.contains(**kw))
            .map(|kw| kw.to_string()),
    );

    ResumeExtractionPreview {
        emails: emails.into_iter().map(ExtractedCandidate::new).collect(),
        phones: phones.into_iter().map(ExtractedCandidate::new).collect(),
        links: links.into_iter().map(ExtractedCandidate::new).collect(),
        skills: skills.into_iter().map(ExtractedCandidate::new).collect(),
        raw_text: text.to_string(),
    }
}

fn dedup_candidates(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in values {
        if seen.insert(value.clone()) {
            out.push(value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdfium_dll_path() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("pdfium.dll")
    }

    fn resume_fixture_path() -> std::path::PathBuf {
        std::path::PathBuf::from("C:\\Dev\\job_assistant\\Resume_TPBIT-BTECH10734231789699780.pdf")
    }

    #[test]
    fn extracts_text_from_real_resume_fixture() {
        let pdfium = load_pdfium(&pdfium_dll_path()).expect("pdfium should load");
        let text = extract_layout_sorted_text(&pdfium, &resume_fixture_path())
            .expect("extraction should succeed");
        assert!(
            !text.trim().is_empty(),
            "extracted text should not be empty"
        );
    }

    #[test]
    fn parses_candidates_from_real_resume_fixture_and_flags_needs_review() {
        let pdfium = load_pdfium(&pdfium_dll_path()).expect("pdfium should load");
        let text = extract_layout_sorted_text(&pdfium, &resume_fixture_path())
            .expect("extraction should succeed");
        let preview = parse_resume_candidates(&text);

        assert!(
            !preview.emails.is_empty(),
            "expected at least one email candidate in the resume"
        );
        for candidate in preview
            .emails
            .iter()
            .chain(preview.phones.iter())
            .chain(preview.links.iter())
        {
            assert!(
                candidate.needs_review,
                "every extracted candidate must be flagged needs_review"
            );
        }
    }

    #[test]
    fn parses_email_from_synthetic_text() {
        let preview =
            parse_resume_candidates("Contact: jane.doe@example.com or visit github.com/janedoe");
        assert_eq!(preview.emails.len(), 1);
        assert_eq!(preview.emails[0].value, "jane.doe@example.com");
        assert!(preview.emails[0].needs_review);
        assert!(
            preview
                .links
                .iter()
                .any(|c| c.value.contains("github.com/janedoe"))
        );
    }

    #[test]
    fn parses_known_skill_keywords() {
        let preview = parse_resume_candidates("Experienced with Rust, React, and PostgreSQL.");
        let values: Vec<_> = preview.skills.iter().map(|c| c.value.as_str()).collect();
        assert!(values.contains(&"rust"));
        assert!(values.contains(&"react"));
        assert!(values.contains(&"postgresql"));
    }
}
