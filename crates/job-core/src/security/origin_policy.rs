use url::Url;

use super::redaction::CoreError;

/// Query parameter prefixes/names stripped from URLs before storage or comparison.
/// These are tracking parameters that carry no identity or security meaning.
const TRACKING_PARAM_PREFIXES: &[&str] = &["utm_"];
const TRACKING_PARAM_EXACT: &[&str] = &["gh_src"];

fn is_tracking_param(name: &str) -> bool {
    TRACKING_PARAM_EXACT.contains(&name)
        || TRACKING_PARAM_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// Remove tracking query parameters (`utm_*`, `gh_src`) from a URL, returning the
/// normalized string. Non-tracking parameters and their order are preserved.
pub fn strip_tracking_params(url: &Url) -> String {
    let mut cleaned = url.clone();
    let retained: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| !is_tracking_param(name))
        .map(|(n, v)| (n.into_owned(), v.into_owned()))
        .collect();

    if retained.is_empty() {
        cleaned.set_query(None);
    } else {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (name, value) in &retained {
            serializer.append_pair(name, value);
        }
        cleaned.set_query(Some(&serializer.finish()));
    }
    cleaned.into()
}

/// Verify that `url_str` is a well-formed `https://` URL whose host exactly matches
/// one of `allowed_domains` (or is a subdomain of one). Plain `http://` and lookalike
/// / unlisted domains are rejected. Returns the tracking-param-stripped URL on success.
pub fn verify_official_url(url_str: &str, allowed_domains: &[&str]) -> Result<String, CoreError> {
    let parsed = Url::parse(url_str).map_err(|_| CoreError::InvalidInput)?;

    if parsed.scheme() != "https" {
        return Err(CoreError::OriginBlocked);
    }

    // An embedded-credential URL (`https://user:pass@host/...`) can smuggle a lookalike
    // display host past a casual read while `host_str()` still resolves to the real
    // (attacker-controlled) host below — reject outright rather than let it through.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoreError::OriginBlocked);
    }

    // A legitimate official job-posting or tenant URL never specifies an explicit port;
    // treat one as a sign of a non-official/lookalike endpoint.
    if parsed.port().is_some() {
        return Err(CoreError::OriginBlocked);
    }

    // `Url::parse` already normalizes internationalized domains to their ASCII/punycode
    // form via IDNA, so `host_str()` below compares on the normalized representation.
    let host = parsed
        .host_str()
        .ok_or(CoreError::InvalidInput)?
        .to_ascii_lowercase();

    let host_allowed = allowed_domains.iter().any(|domain| {
        let domain = domain.to_ascii_lowercase();
        host == domain || host.ends_with(&format!(".{domain}"))
    });

    if !host_allowed {
        return Err(CoreError::OriginBlocked);
    }

    Ok(strip_tracking_params(&parsed))
}

/// Validate a Workday tenant's canonical origin and the SSO origins it is allowed to
/// redirect through, rejecting anything outside the expected `*.myworkdayjobs.com` /
/// `*.workday.com` surface or mismatched with the declared `canonical_tenant_origin`.
pub fn validate_workday_origins(
    canonical_tenant_origin: &str,
    allowed_sso_origins: &[String],
) -> Result<(), CoreError> {
    const WORKDAY_DOMAINS: &[&str] = &["myworkdayjobs.com", "workday.com"];

    verify_official_url(canonical_tenant_origin, WORKDAY_DOMAINS)?;

    for sso_origin in allowed_sso_origins {
        verify_official_url(sso_origin, WORKDAY_DOMAINS)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_plain_http() {
        let result = verify_official_url(
            "http://company.myworkdayjobs.com/careers",
            &["myworkdayjobs.com"],
        );
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }

    #[test]
    fn accepts_https_on_allowed_domain() {
        let result = verify_official_url(
            "https://company.myworkdayjobs.com/careers",
            &["myworkdayjobs.com"],
        );
        assert!(result.is_ok());
    }

    #[test]
    fn rejects_lookalike_domain() {
        let result = verify_official_url(
            "https://company.myworkdayjobs.com.evil.net/careers",
            &["myworkdayjobs.com"],
        );
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }

    #[test]
    fn rejects_unlisted_domain() {
        let result = verify_official_url("https://not-allowed.com/careers", &["myworkdayjobs.com"]);
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }

    #[test]
    fn strips_tracking_params() {
        let cleaned = verify_official_url(
            "https://company.myworkdayjobs.com/careers?utm_source=linkedin&gh_src=abc&job=123",
            &["myworkdayjobs.com"],
        )
        .expect("should be valid");
        assert!(!cleaned.contains("utm_source"));
        assert!(!cleaned.contains("gh_src"));
        assert!(cleaned.contains("job=123"));
    }

    #[test]
    fn validates_workday_origin_pair() {
        let result = validate_workday_origins(
            "https://company.myworkdayjobs.com/careers",
            &["https://company.workday.com/sso".to_string()],
        );
        assert!(result.is_ok());
    }

    #[test]
    fn rejects_embedded_credentials_in_url() {
        let result = verify_official_url(
            "https://user:pass@company.myworkdayjobs.com/careers",
            &["myworkdayjobs.com"],
        );
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }

    #[test]
    fn rejects_unexpected_port() {
        let result = verify_official_url(
            "https://company.myworkdayjobs.com:8443/careers",
            &["myworkdayjobs.com"],
        );
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }

    #[test]
    fn rejects_mismatched_sso_origin() {
        let result = validate_workday_origins(
            "https://company.myworkdayjobs.com/careers",
            &["https://evil.com/sso".to_string()],
        );
        assert_eq!(result, Err(CoreError::OriginBlocked));
    }
}
