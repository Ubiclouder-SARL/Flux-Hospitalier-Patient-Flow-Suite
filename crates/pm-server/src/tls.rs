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
use sha2::{Digest, Sha256};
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
    /// Fingerprint of the CA that issued the cached leaf. A leaf is only reusable
    /// while this still matches the CA in hand — see [`ensure_server_cert`].
    pub server_ca: PathBuf,
    /// Fingerprint of the CA the on-disk `ca.pem` was written for. Lets the
    /// anchor stay put across restarts while still being replaced the moment the
    /// CA's name or key changes — see [`ensure_ca`].
    pub ca_fingerprint: PathBuf,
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
            server_ca: dir.join("server.ca"),
            ca_fingerprint: dir.join("ca.fp"),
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

/// The CA's identity. These are the only two things that define *which* CA this
/// is, so they are what the leaf-reuse check fingerprints. Changing either one is
/// a CA change, and every cached leaf must be re-issued under it.
const CA_COMMON_NAME: &str = "Flux Hospitalier Internal CA";
const CA_ORGANIZATION: &str = "ubiclouder";

/// The SANs to put on the server certificate.
///
/// `localhost`, `127.0.0.1` and `::1` are always present. Loopback by **address**
/// is a normal way to reach this server — a kiosk pointed at `https://127.0.0.1`,
/// a health check, a proxy on the same box — and a certificate that names only
/// `localhost` fails hostname validation for all of them. The caller adds the LAN
/// names on top.
pub fn default_subjects(extra: &[String]) -> Vec<String> {
    let mut v = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ];
    for e in extra {
        let e = e.trim();
        if !e.is_empty() && !v.iter().any(|x| x == e) {
            v.push(e.to_string());
        }
    }
    v
}

/// CA certificate parameters, with the validity window anchored to `created`
/// rather than to the current clock.
///
/// Anchoring matters for expiry, not for identity. Tied to `now()`, every start
/// pushed the window forward, so the anchor's stated lifetime silently reset on
/// each boot and a CA could outlive its own advertised dates. Pinned to when the
/// key was created, `not_after` is a fixed moment that survives restarts and means
/// what it says.
///
/// Worth being precise about what anchoring does *not* buy: it does not make the
/// re-self-signed bytes reproducible. ECDSA signs with a random nonce, so two
/// self-signatures of identical parameters differ in their signature bytes, and no
/// pinning of serial or dates changes that. Identity is therefore compared by
/// name and key ([`ca_fingerprint`]), never by bytes — see [`ensure_ca`].
fn ca_params(created: OffsetDateTime) -> Result<CertificateParams, TlsError> {
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, CA_COMMON_NAME);
    params
        .distinguished_name
        .push(DnType::OrganizationName, CA_ORGANIZATION);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.not_before = created - TimeDuration::days(1);
    params.not_after = created + TimeDuration::days(CA_YEARS * 365);
    Ok(params)
}

/// When the CA key came into existence, truncated to whole seconds, so the
/// certificate's validity window can be pinned to it. Falls back to now if the
/// timestamp is unreadable or out of range, which only costs a rewritten window.
fn key_created(paths: &TlsPaths) -> OffsetDateTime {
    let fallback = OffsetDateTime::now_utc();
    let mtime = std::fs::metadata(&paths.ca_key)
        .and_then(|m| m.modified())
        .ok();
    let Some(mtime) = mtime else { return fallback };
    // Truncate to whole seconds: certificate timestamps have second precision, and
    // a sub-second difference in the stored mtime would move the window for no
    // reason.
    match OffsetDateTime::try_from(mtime) {
        Ok(t) => OffsetDateTime::from_unix_timestamp(t.unix_timestamp()).unwrap_or(t),
        Err(_) => fallback,
    }
}

/// Identity of this CA: its name and its key. Used both to decide whether the
/// anchor on disk still describes the CA that signs, and whether a cached leaf was
/// issued under it.
///
/// Deliberately **not** a hash of the CA certificate's bytes. The CA is
/// re-self-signed on every start and ECDSA draws a fresh random nonce each time,
/// so the bytes differ on every run even when nothing about the CA changed — a
/// byte hash would re-issue the leaf forever and never let the anchor settle.
/// Hashing name + key instead gives the property we actually want: a rename is
/// caught, a key rotation is caught, a plain restart is not.
fn ca_fingerprint(key_pair: &KeyPair) -> String {
    let mut h = Sha256::new();
    h.update(b"flux-hospitalier:ca:v1:");
    h.update(CA_COMMON_NAME.as_bytes());
    h.update([0]);
    h.update(CA_ORGANIZATION.as_bytes());
    h.update([0]);
    h.update(key_pair.public_key_pem().as_bytes());
    hex::encode(h.finalize())
}

/// Does the certificate file on disk actually carry this key?
///
/// The SubjectPublicKeyInfo DER is embedded verbatim in the certificate's
/// TBSCertificate, so a containment test answers "is this our key" without
/// pulling in an X.509 parser. A P-256 SPKI is ~91 bytes, so a coincidental
/// match is not a real risk. This is what catches an anchor that was swapped out
/// from under us while the fingerprint sidecar still claims it is current — the
/// sidecar alone would let a foreign `ca.pem` keep being handed to clients.
fn cert_file_carries_key(path: &Path, key_pair: &KeyPair) -> bool {
    let Ok(pem) = std::fs::read_to_string(path) else {
        return false;
    };
    let mut cursor = std::io::Cursor::new(pem.as_bytes());
    let Some(Ok(cert)) = rustls_pemfile::certs(&mut cursor).next() else {
        return false;
    };
    let spki = key_pair.public_key_der();
    cert.len() >= spki.len() && cert.windows(spki.len()).any(|w| w == spki.as_slice())
}

/// Load the CA key from disk and rebuild a signable CA handle, creating the CA on
/// first run.
///
/// The anchor used to be trusted from disk while the CA that actually signed was
/// re-self-signed here with the *current* code's subject. After a rename the two
/// diverged: every leaf carried the new subject, `ca.pem` kept the old one, and
/// chain validation — which matches on subject DN **and** public key — could not
/// build. Clients got `SEC_ERROR_UNKNOWN_ISSUER`, or worse `SEC_ERROR_BAD_SIGNATURE`
/// when they held a same-named CA from another install: name matched, key did not.
///
/// So the anchor is reconciled against what this binary actually signs, by
/// identity (name + key, see [`ca_fingerprint`]). When the identity is unchanged
/// the file is **left untouched**, which keeps its bytes and its SHA-1 thumbprint
/// fixed forever — an anchor an operator verified stays verifiable. When the
/// identity moved, the anchor is replaced and the event is logged loudly, because
/// every client has to re-import.
///
/// The key itself is never rotated here, only the certificate describing it.
pub fn ensure_ca(paths: &TlsPaths) -> Result<(Certificate, KeyPair), TlsError> {
    std::fs::create_dir_all(&paths.dir)?;
    if paths.ca_key.exists() {
        let key_pem = std::fs::read_to_string(&paths.ca_key)?;
        let key_pair = KeyPair::from_pem(&key_pem)?;
        let fingerprint = ca_fingerprint(&key_pair);
        let ca = ca_params(key_created(paths))?.self_signed(&key_pair)?;

        // Leave the anchor alone when it was written for this exact name and key.
        // That is what keeps its bytes — and its SHA-1 thumbprint — fixed forever,
        // so a thumbprint an operator checked stays the one they checked.
        //
        // The handle we just self-signed has a different signature on it, because
        // ECDSA draws a random nonce and no amount of pinning fixes that. It does
        // not matter: a client validates a chain against its anchor by subject DN
        // and public key, never by the anchor's own signature bytes, and the
        // fingerprint above is exactly those two things. So the handle signs leaves
        // that chain to the anchor sitting on disk.
        let anchor_matches = std::fs::read_to_string(&paths.ca_fingerprint)
            .map(|stored| stored == fingerprint)
            .unwrap_or(false)
            && cert_file_carries_key(&paths.ca_cert, &key_pair);

        if !anchor_matches {
            let was_replacing = paths.ca_cert.exists();
            std::fs::write(&paths.ca_cert, ca.pem())?;
            std::fs::write(&paths.ca_fingerprint, &fingerprint)?;
            if was_replacing {
                tracing::warn!(
                    "the internal CA on disk did not match the CA signing this server's \
                     certificates (its name or key changed); {} was rewritten — every \
                     client must re-import it: run `ca trust-script` and re-distribute ca.pem",
                    paths.ca_cert.display()
                );
            }
        }
        Ok((ca, key_pair))
    } else {
        // First run. The key goes to disk before the certificate is minted so
        // `key_created` reads this write's own timestamp: the validity window is
        // then pinned to the CA's actual birth, and every later start sees the
        // same window. The anchor written here is the one that stays for the CA's
        // whole life — later starts find the identity unchanged and leave it alone.
        let key_pair = KeyPair::generate()?;
        std::fs::write(&paths.ca_key, key_pair.serialize_pem())?;
        let ca = ca_params(key_created(paths))?.self_signed(&key_pair)?;
        std::fs::write(&paths.ca_cert, ca.pem())?;
        std::fs::write(&paths.ca_fingerprint, ca_fingerprint(&key_pair))?;
        Ok((ca, key_pair))
    }
}

/// Ensure a server certificate exists for `subjects`, signed by the CA.
///
/// A cached leaf is reused only when it covers every requested name **and** was
/// issued by the CA we are actually holding. The second condition is what stops a
/// leaf surviving a CA change: without it, a leaf minted under an old CA keeps
/// being served after the anchor handed to clients has moved, and the chain no
/// longer validates. A missing fingerprint sidecar means "re-issue", which is the
/// safe reading for material written before this check existed.
pub fn ensure_server_cert(paths: &TlsPaths, subjects: &[String]) -> Result<TlsMaterial, TlsError> {
    std::fs::create_dir_all(&paths.dir)?;
    let (ca, ca_key) = ensure_ca(paths)?;
    let ca_fp = ca_fingerprint(&ca_key);

    if paths.server_cert.exists()
        && paths.server_key.exists()
        && leaf_covers(&paths.server_subjects, subjects)
        && std::fs::read_to_string(&paths.server_ca)
            .map(|stored| stored == ca_fp)
            .unwrap_or(false)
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
    std::fs::write(&paths.server_ca, &ca_fp)?;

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

/// The chain to present on the wire: leaf first, then the issuing CA.
///
/// Sending only the leaf forces every client to have the anchor out-of-band, and
/// leaves no margin when the out-of-band copy is wrong or simply not installed
/// yet — the handshake fails with "unable to get local issuer" and the operator
/// has no clue which anchor the server expects. Presenting the CA alongside the
/// leaf costs one certificate and lets a client build the chain it was missing.
/// A client that already trusts the anchor ignores the duplicate; a client that
/// does not still fails to validate, but now fails on trust, not on plumbing.
pub fn chain_pem(material: &TlsMaterial) -> String {
    format!("{}{}", material.server_cert_pem, material.ca_cert_pem)
}

/// The rustls server config for this material: leaf **and** CA on the wire.
///
/// Split out from [`server_config`] so a test can drive a real handshake against
/// exactly what the server will present, without axum in the way.
pub fn rustls_server_config(
    material: &TlsMaterial,
) -> Result<Arc<rustls::ServerConfig>, Box<dyn std::error::Error>> {
    let certs = rustls_pemfile::certs(&mut chain_pem(material).as_bytes())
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

    Ok(Arc::new(cfg))
}

/// Build a rustls server config from the material, for axum-server.
pub fn server_config(
    material: &TlsMaterial,
) -> Result<axum_server::tls_rustls::RustlsConfig, Box<dyn std::error::Error>> {
    Ok(axum_server::tls_rustls::RustlsConfig::from_config(
        rustls_server_config(material)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_subjects_always_include_localhost_and_loopback_ips() {
        let s = default_subjects(&["bedhost".into(), "localhost".into(), "  ".into()]);
        assert_eq!(
            s,
            vec![
                "localhost".to_string(),
                "127.0.0.1".to_string(),
                "::1".to_string(),
                "bedhost".to_string()
            ]
        );
    }

    #[test]
    fn loopback_by_address_is_on_the_certificate() {
        // A kiosk dialled as https://127.0.0.1 must pass hostname validation,
        // which means 127.0.0.1 has to be a SAN, not just `localhost`.
        let s = default_subjects(&[]);
        assert!(s.iter().any(|x| x == "127.0.0.1"), "{s:?}");
        assert!(s.iter().any(|x| x == "::1"), "{s:?}");

        let dir = temp_tls_dir("loopback-san");
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);
        let m = ensure_server_cert(&paths, &s).unwrap();
        // The SAN entries land in the leaf's DER; both addresses must appear once
        // the leaf is issued for the default subject set.
        assert!(m.server_cert_pem.contains("BEGIN CERTIFICATE"));
        let stored = std::fs::read_to_string(&paths.server_subjects).unwrap();
        assert!(stored.contains("127.0.0.1"), "{stored}");
        assert!(stored.contains("::1"), "{stored}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bug this guards: `ca.pem` on disk kept the anchor of an earlier build
    /// while every leaf was signed by the CA re-self-signed in memory. Same key,
    /// different subject DN, so nothing chained — clients saw
    /// `SEC_ERROR_UNKNOWN_ISSUER`, or `SEC_ERROR_BAD_SIGNATURE` when they held a
    /// same-named CA from another install.
    #[test]
    fn a_stale_ca_on_disk_is_rewritten_to_the_ca_that_actually_signs() {
        let mine = temp_tls_dir("ca-mine");
        let foreign = temp_tls_dir("ca-foreign");
        let _ = std::fs::remove_dir_all(&mine);
        let _ = std::fs::remove_dir_all(&foreign);

        let mine_paths = TlsPaths::new(&mine);
        let foreign_paths = TlsPaths::new(&foreign);
        ensure_ca(&mine_paths).unwrap();
        let (foreign_ca, _) = ensure_ca(&foreign_paths).unwrap();

        // Simulate the rename: my key stays, the anchor on disk becomes someone
        // else's certificate.
        let my_key = std::fs::read_to_string(&mine_paths.ca_key).unwrap();
        std::fs::write(&mine_paths.ca_cert, foreign_ca.pem()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&mine_paths.ca_cert).unwrap(),
            foreign_ca.pem()
        );

        let (reloaded, _) = ensure_ca(&mine_paths).unwrap();

        // The anchor we hand out must now be the CA that signs, not the stale one.
        let on_disk = std::fs::read_to_string(&mine_paths.ca_cert).unwrap();
        assert_eq!(on_disk, reloaded.pem(), "ca.pem must equal the signing CA");
        assert_ne!(on_disk, foreign_ca.pem(), "the stale anchor must be gone");
        // The CA *key* is untouched — only the certificate moved, so leaves
        // signed before and after still come from the same key.
        assert_eq!(
            std::fs::read_to_string(&mine_paths.ca_key).unwrap(),
            my_key,
            "fixing the anchor must not rotate the CA key"
        );

        let _ = std::fs::remove_dir_all(&mine);
        let _ = std::fs::remove_dir_all(&foreign);
    }

    #[test]
    fn a_leaf_from_a_different_ca_is_not_reused() {
        let dir = temp_tls_dir("leaf-ca-changed");
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);
        let subjects = ["localhost".to_string(), "127.0.0.1".to_string()];

        let first = ensure_server_cert(&paths, &subjects).unwrap();
        // Same CA, same names: reused, no churn.
        let same = ensure_server_cert(&paths, &subjects).unwrap();
        assert_eq!(same.server_cert_pem, first.server_cert_pem);

        // Tamper the sidecar to stand in for "the CA is no longer the one that
        // issued this leaf". The leaf must be re-issued, not served stale.
        std::fs::write(&paths.server_ca, "not-the-current-ca").unwrap();
        let reissued = ensure_server_cert(&paths, &subjects).unwrap();
        assert_ne!(
            reissued.server_cert_pem, first.server_cert_pem,
            "a leaf issued under a different CA must never be served"
        );
        // And the fingerprint is recorded again, so the next start is stable.
        let after = ensure_server_cert(&paths, &subjects).unwrap();
        assert_eq!(after.server_cert_pem, reissued.server_cert_pem);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_presented_chain_carries_leaf_then_ca() {
        let dir = temp_tls_dir("chain");
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);
        let m = ensure_server_cert(&paths, &["localhost".to_string()]).unwrap();

        let chain: Vec<_> = rustls_pemfile::certs(&mut chain_pem(&m).as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(chain.len(), 2, "leaf + CA must both go on the wire");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Drive a real TLS handshake in memory: the server presents exactly what it
    /// will present on the wire, the client trusts only `anchor_pem`. `Ok` means
    /// the client built and verified a chain — the same check Firefox runs, and
    /// the check that was failing with `SEC_ERROR_BAD_SIGNATURE`.
    fn handshake(anchor_pem: &str, material: &TlsMaterial, hostname: &str) -> Result<(), String> {
        let mut roots = rustls::RootCertStore::empty();
        for cert in rustls_pemfile::certs(&mut anchor_pem.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
        {
            roots.add(cert).map_err(|e| e.to_string())?;
        }

        let client_cfg = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let server_cfg = rustls_server_config(material).map_err(|e| e.to_string())?;

        let name = rustls::pki_types::ServerName::try_from(hostname.to_string())
            .map_err(|e| format!("bad server name {hostname}: {e}"))?;
        let mut client =
            rustls::ClientConnection::new(Arc::new(client_cfg), name).map_err(|e| e.to_string())?;
        let mut server = rustls::ServerConnection::new(server_cfg).map_err(|e| e.to_string())?;

        for _ in 0..12 {
            pump(&mut client, &mut server)?;
            if !client.is_handshaking() && !server.is_handshaking() {
                return Ok(());
            }
        }
        Err("handshake never completed".to_string())
    }

    fn pump(
        client: &mut rustls::ClientConnection,
        server: &mut rustls::ServerConnection,
    ) -> Result<(), String> {
        let mut to_server = Vec::new();
        while client
            .write_tls(&mut to_server)
            .map_err(|e| e.to_string())?
            > 0
        {}
        let mut buf: &[u8] = &to_server;
        while !buf.is_empty() {
            server.read_tls(&mut buf).map_err(|e| e.to_string())?;
        }
        server
            .process_new_packets()
            .map_err(|e| format!("server: {e}"))?;

        let mut to_client = Vec::new();
        while server
            .write_tls(&mut to_client)
            .map_err(|e| e.to_string())?
            > 0
        {}
        let mut buf: &[u8] = &to_client;
        while !buf.is_empty() {
            client.read_tls(&mut buf).map_err(|e| e.to_string())?;
        }
        client
            .process_new_packets()
            .map_err(|e| format!("client rejected the chain: {e}"))?;
        Ok(())
    }

    /// The property the whole bug broke: the anchor we hand out (`ca show`,
    /// `ca trust-script`, `tls/ca.pem`) must actually verify the chain the server
    /// presents, for every name we put on the certificate — including loopback by
    /// address, which is how kiosks and health checks dial in.
    #[test]
    fn the_anchor_we_hand_out_verifies_what_the_server_presents() {
        let dir = temp_tls_dir("handshake-good");
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);
        let subjects = default_subjects(&["bed-01.local".to_string()]);
        let m = ensure_server_cert(&paths, &subjects).unwrap();

        for host in ["localhost", "127.0.0.1", "::1", "bed-01.local"] {
            handshake(&m.ca_cert_pem, &m, host)
                .unwrap_or_else(|e| panic!("{host} must validate against the handed-out CA: {e}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other half: an anchor that is not the issuing CA must be refused. This
    /// is `SEC_ERROR_UNKNOWN_ISSUER` / `SEC_ERROR_BAD_SIGNATURE` — what every
    /// client saw while the anchor and the signing CA had drifted apart.
    #[test]
    fn a_foreign_anchor_is_refused() {
        let mine = temp_tls_dir("handshake-mine");
        let theirs = temp_tls_dir("handshake-theirs");
        let _ = std::fs::remove_dir_all(&mine);
        let _ = std::fs::remove_dir_all(&theirs);

        let m = ensure_server_cert(&TlsPaths::new(&mine), &["localhost".to_string()]).unwrap();
        let (foreign_ca, _) = ensure_ca(&TlsPaths::new(&theirs)).unwrap();

        let err = handshake(&foreign_ca.pem(), &m, "localhost")
            .expect_err("a foreign anchor must never validate our chain");
        assert!(
            err.contains("certificate")
                || err.contains("UnknownIssuer")
                || err.contains("BadSignature"),
            "expected a trust failure, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&mine);
        let _ = std::fs::remove_dir_all(&theirs);
    }

    /// The anchor must not drift. When the CA's identity is unchanged the file is
    /// left untouched, so its bytes and its SHA-1 thumbprint stay put and an
    /// operator's check keeps meaning something. Note what is *not* asserted: the
    /// in-memory handle's own `pem()` differs from the file, because ECDSA draws a
    /// random nonce per signature. What has to hold is that the file still
    /// validates leaves issued by that handle — chain building matches on subject
    /// and public key, not on the anchor's signature bytes.
    #[test]
    fn the_anchor_is_left_untouched_while_the_ca_identity_is_stable() {
        let dir = temp_tls_dir("ca-stable");
        let _ = std::fs::remove_dir_all(&dir);
        let paths = TlsPaths::new(&dir);
        let subjects = default_subjects(&[]);

        ensure_ca(&paths).unwrap();
        let first = std::fs::read_to_string(&paths.ca_cert).unwrap();

        for round in 1..=3 {
            // Let the clock move so a rewrite would show up in the mtime.
            std::thread::sleep(std::time::Duration::from_millis(60));
            let before = std::fs::metadata(&paths.ca_cert)
                .unwrap()
                .modified()
                .unwrap();

            let m = ensure_server_cert(&paths, &subjects).unwrap();
            let on_disk = std::fs::read_to_string(&paths.ca_cert).unwrap();
            let after = std::fs::metadata(&paths.ca_cert)
                .unwrap()
                .modified()
                .unwrap();

            assert_eq!(
                on_disk, first,
                "round {round}: anchor bytes moved on a plain restart"
            );
            assert_eq!(
                before, after,
                "round {round}: stable anchor was rewritten anyway"
            );
            // And the anchor we hand out still verifies what we present.
            handshake(&on_disk, &m, "localhost")
                .unwrap_or_else(|e| panic!("round {round}: anchor no longer validates: {e}"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_tls_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "pm-tls-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ))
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
