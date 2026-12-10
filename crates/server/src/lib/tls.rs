use std::sync::OnceLock;

use openssl::error::ErrorStack;
use openssl::ssl::{SslConnector, SslConnectorBuilder, SslMethod};
use openssl::x509::X509;

pub fn connector() -> Result<SslConnector, ErrorStack> {
    static CONNECTOR: OnceLock<SslConnector> = OnceLock::new();
    if let Some(connector) = CONNECTOR.get() {
        return Ok(connector.clone());
    }
    let connector = builder()?.build();
    Ok(CONNECTOR.get_or_init(|| connector).clone())
}

pub fn builder() -> Result<SslConnectorBuilder, ErrorStack> {
    let mut builder = SslConnector::builder(SslMethod::tls_client())?;
    for certificate in system_roots() {
        let _ = builder.cert_store_mut().add_cert(certificate.clone());
    }
    Ok(builder)
}

fn system_roots() -> &'static [X509] {
    static ROOTS: OnceLock<Vec<X509>> = OnceLock::new();
    ROOTS.get_or_init(|| {
        rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .filter_map(|certificate| X509::from_der(certificate).ok())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_connector_is_built_once_and_trusts_the_system_roots() {
        let first = connector().unwrap();
        let second = connector().unwrap();
        assert!(std::ptr::eq(first.context(), second.context()));
        assert!(!system_roots().is_empty());
    }
}
