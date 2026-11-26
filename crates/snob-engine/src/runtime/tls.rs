//! Safe TLS root trust configuration and certificate bundle validation
//! wrappers so fronts never depend on `reqwest` or `snob-ig`.

pub use snob_ig::http::{CAN_NARROW, Trust, use_trust};

/// Validates that `pem` parses as at least one X.509 certificate in PEM form.
///
/// Checking non-emptiness is essential: an empty or non-PEM file parses as an
/// empty bundle in some parsers unless rejected explicitly.
pub fn holds_pem_certificates(pem: &[u8]) -> anyhow::Result<()> {
    match snob_ig::http::reqwest::Certificate::from_pem_bundle(pem) {
        Ok(found) if !found.is_empty() => Ok(()),
        Ok(_) => anyhow::bail!("it holds no PEM certificates"),
        Err(e) => Err(anyhow::anyhow!("{e}")),
    }
}

/// Returns whether `der` parses as a valid DER-encoded X.509 certificate.
pub fn is_der_certificate(der: &[u8]) -> bool {
    snob_ig::http::reqwest::Certificate::from_der(der).is_ok()
}
