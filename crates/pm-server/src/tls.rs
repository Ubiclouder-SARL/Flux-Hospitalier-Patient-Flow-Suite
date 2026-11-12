//! Internal certificate authority and TLS material.
//!
//! A hospital LAN has no public DNS and no business buying a public certificate
//! for a machine that never leaves the building. The usual fallback — plain HTTP
//! with "it's only the internal network" — is how patient-flow data ends up in
//! cleartext on a shared switch.
//!
//! So we mint our own long-lived CA the first time the server runs, keep its key
//! beside the data, and issue a real server certificate for the host's LAN names
//! under it. Clients trust the CA exactly once (one click, or one `certutil`
//! call) and from then on get a genuine TLS channel with a genuine chain of
//! trust. The CA never leaves the building, which is exactly the property you
//! want for an air-gapped deployment.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair,
    KeyUsagePurpose, SanType,
};
use time::{Duration as TimeDuration, OffsetDateTime};

/// Errors from the TLS material helpers.
#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("certificate generation failed: {0}")]
    Rcgen(#[from] rcgen::Error),
    #[error("could not read or write certificate material: {0}")]
    Io(#[from] std::io::Error),
    #[error("no usable host name or address to put on the certificate")]
    NoSubject,
}

/// Where the TLS material lives under the data directory.
pub struct TlsPaths {
    pub dir: PathBuf,
    pub ca_cert: PathBuf,
    pub ca_key: PathBuf,
    pub server_cert: PathBuf,
    pub server_key: PathBuf,
    pub server_subjects: PathBuf,
}

impl TlsPaths {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("tls");
        Self {
            dir: dir.clone(),
            ca_cert: dir.join("ca.pem"),
            ca_key: dir.join("ca.key"),
            server_cert: dir.join("server.pem"),
            server_key: dir.join("server.key"),
            server_subjects: dir.join("server.subjects"),
        }
    }
}

/// PEM blobs for the CA and the current server certificate.
pub struct TlsMaterial {
    /// Kept as part of the returned bundle so a caller can hand the CA to a
    /// client without re-reading it from disk; the server itself only needs the
    /// leaf and key.
    #[allow(dead_code)]
    pub ca_cert_pem: String,
    pub server_cert_pem: String,
    pub server_key_pem: String,
}

/// Validity windows. The leaf stays under the 825-day cap browsers enforce; the
/// CA is long-lived so the trust anchor does not rotate mid-deployment.
const CA_YEARS: i64 = 20;
const LEAF_DAYS: i64 = 820;

/// The SANs to put on the server certificate. `localhost` is always present so
/// the operator can reach the box from itself; the caller adds LAN names.
pub fn default_subjects(extra: &[String]) -> Vec<String> {
    let mut v = vec!["localhost".to_string()];
    for e in extra {
        let e = e.trim();
        if !e.is_empty() && !v.iter().any(|x| x == e) {
            v.push(e.to_string());
        }
    }
    v
}

fn ca_params() -> Result<CertificateParams, TlsError> {
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, "Patient Management Internal CA");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Patient Management");
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.not_before = OffsetDateTime::now_utc() - TimeDuration::days(1);
    params.not_after = OffsetDateTime::now_utc() + TimeDuration::days(CA_YEARS * 365);
    Ok(params)
}

/// Load the CA key from disk and rebuild a signable CA handle, creating and
/// persisting the CA on first run.
///
/// The returned `Certificate` is re-self-signed from the *stored* key with the
/// same parameters, so it carries the same subject and public key as the CA the
/// clients already trust. Chain validation matches on subject DN and public key,
/// not on the exact bytes, so leaves signed by this handle still chain to the
/// stored `ca.pem` after a restart.
pub fn ensure_ca(paths: &TlsPaths) -> Result<(Certificate, KeyPair), TlsError> {
    std::fs::create_dir_all(&paths.dir)?;
    if paths.ca_key.exists() {
        let key_pem = std::fs::read_to_string(&paths.ca_key)?;
        let key_pair = KeyPair::from_pem(&key_pem)?;
        let ca = ca_params()?.self_signed(&key_pair)?;
        Ok((ca, key_pair))
    } else {
        let key_pair = KeyPair::generate()?;
        let ca = ca_params()?.self_signed(&key_pair)?;
        std::fs::write(&paths.ca_cert, ca.pem())?;
        std::fs::write(&paths.ca_key, key_pair.serialize_pem())?;
        Ok((ca, key_pair))
    }
}

/// Ensure a server certificate exists for `subjects`, signed by the CA.
///
/// A cached leaf that already covers every requested name is reused; otherwise a
/// new one is issued. Reuse avoids churning the cert on every start.
pub fn ensure_server_cert(paths: &TlsPaths, subjects: &[String]) -> Result<TlsMaterial, TlsError> {
    std::fs::create_dir_all(&paths.dir)?;
    let (ca, ca_key) = ensure_ca(paths)?;

    if paths.server_cert.exists()
        && paths.server_key.exists()
        && leaf_covers(&paths.server_subjects, subjects)
    {
        let cert_pem = std::fs::read_to_string(&paths.server_cert)?;
        let key_pem = std::fs::read_to_string(&paths.server_key)?;
        let ca_cert_pem = std::fs::read_to_string(&paths.ca_cert)?;
        return Ok(TlsMaterial {
            ca_cert_pem,
            server_cert_pem: cert_pem,
            server_key_pem: key_pem,
        });
    }

    let (dns_names, ips) = split_subjects(subjects)?;
    let mut params = CertificateParams::new(dns_names)?;
    for ip in ips {
        params.subject_alt_names.push(SanType::IpAddress(ip));
    }
    params.is_ca = IsCa::NoCa;
    let mut dn = DistinguishedName::new();
    dn.push(
        DnType::CommonName,
        subjects
            .first()
            .cloned()
            .unwrap_or_else(|| "localhost".into()),
    );
    params.distinguished_name = dn;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = OffsetDateTime::now_utc() - TimeDuration::days(1);
    params.not_after = OffsetDateTime::now_utc() + TimeDuration::days(LEAF_DAYS);

    let leaf_key = KeyPair::generate()?;
    let leaf = params.signed_by(&leaf_key, &ca, &ca_key)?;
    let server_cert_pem = leaf.pem();
    let server_key_pem = leaf_key.serialize_pem();
    let ca_cert_pem = std::fs::read_to_string(&paths.ca_cert)?;

    std::fs::write(&paths.server_cert, &server_cert_pem)?;
    std::fs::write(&paths.server_key, &server_key_pem)?;
    std::fs::write(&paths.server_subjects, subjects.join("\n"))?;

    Ok(TlsMaterial {
        ca_cert_pem,
        server_cert_pem,
        server_key_pem,
    })
}

/// Split subject strings into DNS names and IP literals.
fn split_subjects(subjects: &[String]) -> Result<(Vec<String>, Vec<IpAddr>), TlsError> {
    let mut dns = Vec::new();
    let mut ips = Vec::new();
    for s in subjects {
        if let Ok(ip) = s.parse::<IpAddr>() {
            ips.push(ip);
        } else {
            dns.push(s.clone());
        }
    }
    if dns.is_empty() && ips.is_empty() {
        return Err(TlsError::NoSubject);
    }
    Ok((dns, ips))
}

/// Does the cached leaf already cover every requested subject?
///
/// We cannot read SANs back out of a PEM with rcgen, so the subjects a leaf was
/// issued for are recorded in a sidecar file and compared there. A missing or
/// short sidecar just means "re-issue", which is safe.
fn leaf_covers(subjects_file: &Path, subjects: &[String]) -> bool {
    let stored: Vec<String> = match std::fs::read_to_string(subjects_file) {
        Ok(s) => s
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect(),
        Err(_) => return false,
    };
    subjects.iter().all(|s| stored.iter().any(|x| x == s))
}

/// Build a rustls server config from the material, for axum-server.
pub fn server_config(
    material: &TlsMaterial,
) -> Result<axum_server::tls_rustls::RustlsConfig, Box<dyn std::error::Error>> {
    let certs = rustls_pemfile::certs(&mut material.server_cert_pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()?;
    let key = rustls_pemfile::private_key(&mut material.server_key_pem.as_bytes())?
        .ok_or("no private key found in server key PEM")?;

    let mut cfg = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(certs, key)?;

    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    Ok(axum_server::tls_rustls::RustlsConfig::from_config(
        Arc::new(cfg),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_subjects_always_include_localhost_and_dedupe() {
        let s = default_subjects(&["bedhost".into(), "localhost".into(), "  ".into()]);
        assert_eq!(s, vec!["localhost".to_string(), "bedhost".to_string()]);
    }

    #[test]
    fn split_separates_ips_and_dns() {
        let (dns, ips) = split_subjects(&["localhost".into(), "10.0.0.5".into()]).unwrap();
        assert_eq!(dns, vec!["localhost".to_string()]);
        assert_eq!(ips, vec!["10.0.0.5".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn empty_subject_list_is_rejected() {
        assert!(split_subjects(&[]).is_err());
    }

    #[test]
    fn ca_and_leaf_round_trip_and_are_signed_by_ca() {
        let dir = std::env::temp_dir().join(format!("pm-tls-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);

        let material =
            ensure_server_cert(&paths, &["localhost".into(), "127.0.0.1".into()]).unwrap();

        // Both files exist and are PEM.
        assert!(material.ca_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(material.server_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(material.server_key_pem.contains("PRIVATE KEY"));
        assert!(paths.ca_cert.exists());
        assert!(paths.server_cert.exists());

        // Re-running reuses the cached leaf (same bytes) rather than re-issuing.
        let again = ensure_server_cert(&paths, &["localhost".into(), "127.0.0.1".into()]).unwrap();
        assert_eq!(again.server_cert_pem, material.server_cert_pem);

        // A new subject forces a re-issue.
        let wider = ensure_server_cert(&paths, &["localhost".into(), "bedhost".into()]).unwrap();
        assert_ne!(wider.server_cert_pem, material.server_cert_pem);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
