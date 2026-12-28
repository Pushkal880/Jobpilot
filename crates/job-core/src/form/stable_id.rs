use crate::models::form::FieldRiskLevel;

/// Compute a deterministic stable identifier for a form field from attributes that
/// survive DOM re-renders (unlike auto-generated element ids such as React's `:r1a:`).
///
/// `stable_id = BLAKE3(step_index || automation_or_name_attr || normalized_label || parent_fieldset_heading)`
pub fn compute_stable_id(
    step_index: u32,
    automation_or_name_attr: &str,
    normalized_label: &str,
    parent_fieldset_heading: &str,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&step_index.to_le_bytes());
    hasher.update(automation_or_name_attr.as_bytes());
    hasher.update(normalized_label.as_bytes());
    hasher.update(parent_fieldset_heading.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Normalize a visible field label for stable hashing: lowercase, trimmed, and with
/// internal whitespace collapsed, so cosmetic re-renders don't change the stable_id.
pub fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Classify a field's sensitivity from its label/name so the UI can require explicit
/// review before autofilling or submitting values for EEO, sponsorship, salary,
/// essay, file-input, and password fields.
pub fn classify_field_risk(label_or_name: &str, field_type: &str) -> FieldRiskLevel {
    let lower = label_or_name.to_lowercase();
    let field_type = field_type.to_lowercase();

    if field_type == "password" {
        return FieldRiskLevel::Critical;
    }

    if field_type == "file" {
        return FieldRiskLevel::High;
    }

    const EEO_TERMS: &[&str] = &[
        "race",
        "ethnicity",
        "gender",
        "disability",
        "veteran",
        "eeo",
    ];
    const SPONSORSHIP_TERMS: &[&str] =
        &["sponsorship", "visa", "work authorization", "citizenship"];
    const SALARY_TERMS: &[&str] = &["salary", "compensation", "expected pay", "desired pay"];
    const ESSAY_TERMS: &[&str] = &[
        "why do you",
        "cover letter",
        "tell us about",
        "describe a time",
    ];

    if EEO_TERMS.iter().any(|t| lower.contains(t))
        || SPONSORSHIP_TERMS.iter().any(|t| lower.contains(t))
    {
        return FieldRiskLevel::Critical;
    }

    if SALARY_TERMS.iter().any(|t| lower.contains(t))
        || ESSAY_TERMS.iter().any(|t| lower.contains(t))
    {
        return FieldRiskLevel::High;
    }

    FieldRiskLevel::Low
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_id_is_invariant_to_dom_element_id_changes() {
        // The DOM-generated element id (e.g. React's `:r1a:`) is deliberately not part
        // of the hash input, so it must not affect the result even if it changes between renders.
        let id_before = compute_stable_id(0, "first_name", "first name", "personal info");
        let id_after = compute_stable_id(0, "first_name", "first name", "personal info");
        assert_eq!(id_before, id_after);
    }

    #[test]
    fn stable_id_changes_when_label_changes() {
        let id_a = compute_stable_id(0, "first_name", "first name", "personal info");
        let id_b = compute_stable_id(0, "first_name", "given name", "personal info");
        assert_ne!(id_a, id_b);
    }

    #[test]
    fn normalize_label_collapses_whitespace_and_case() {
        assert_eq!(normalize_label("  First   Name "), "first name");
    }

    #[test]
    fn classifies_password_as_critical() {
        assert_eq!(
            classify_field_risk("Password", "password"),
            FieldRiskLevel::Critical
        );
    }

    #[test]
    fn classifies_file_input_as_high() {
        assert_eq!(
            classify_field_risk("Upload resume", "file"),
            FieldRiskLevel::High
        );
    }

    #[test]
    fn classifies_sponsorship_question_as_critical() {
        assert_eq!(
            classify_field_risk(
                "Will you now or in the future require sponsorship?",
                "radio"
            ),
            FieldRiskLevel::Critical
        );
    }

    #[test]
    fn classifies_salary_question_as_high() {
        assert_eq!(
            classify_field_risk("Expected salary", "text"),
            FieldRiskLevel::High
        );
    }

    #[test]
    fn classifies_ordinary_field_as_low() {
        assert_eq!(
            classify_field_risk("First name", "text"),
            FieldRiskLevel::Low
        );
    }
}
