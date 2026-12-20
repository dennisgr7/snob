pub use snob_ig::http::{CAN_NARROW, Trust, use_trust};

pub fn holds_pem_certificates(pem: &[u8]) -> anyhow::Result<()> {
    match snob_ig::http::reqwest::Certificate::from_pem_bundle(pem) {
        Ok(found) if !found.is_empty() => Ok(()),
        Ok(_) => anyhow::bail!("it holds no PEM certificates"),
        Err(e) => Err(anyhow::anyhow!("{e}")),
    }
}

pub fn is_der_certificate(der: &[u8]) -> bool {
    snob_ig::http::reqwest::Certificate::from_der(der).is_ok()
}
