//! Certificates of your own, for servers the usual authorities don't know, or that ask who you are

use std::fs;
use std::path::Path;

use rustls::RootCertStore;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::CertifiedKey;
use ureq::tls::{Certificate, ClientCert, PrivateKey, RootCerts};

use crate::Result;

#[derive(Clone, Debug, Default)]
pub struct Certificates {
    pub(crate) roots: Option<RootCerts>,
    pub(crate) client: Option<ClientCert>,
}

impl Certificates {
    /// Reads PEM files. `cacert` is trusted in addition to the usual ones. Without `key`, the key is in `cert`.
    /// What is wrong is said here, because the network library would only stop the program.
    pub fn read(cacert: Option<&Path>, cert: Option<&Path>, key: Option<&Path>) -> Result<Self> {
        let mut certificates = Certificates::default();
        if let Some(path) = cacert {
            let own = read_certificates(path)?;
            let mut store = RootCertStore::empty();
            for certificate in &own {
                store
                    .add(certificate.clone())
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            }
            let usual = webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .map(|der| Certificate::from_der(der));
            let own = own.iter().map(|der| Certificate::from_der(der).to_owned());
            certificates.roots = Some(RootCerts::new_with_certs(
                &usual.chain(own).collect::<Vec<_>>(),
            ));
        }
        match (cert, key) {
            (Some(cert), key) => {
                certificates.client = Some(read_client(cert, key.unwrap_or(cert))?);
            }
            (None, Some(_)) => return Err("A key needs its certificate, too".into()),
            (None, None) => {}
        }
        Ok(certificates)
    }
}

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn read_certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let found: Vec<_> = CertificateDer::pem_slice_iter(&read_bytes(path)?)
        .collect::<std::result::Result<_, _>>()
        .unwrap_or_default();
    match found.is_empty() {
        true => Err(format!("{}: No certificate in PEM form", path.display())),
        false => Ok(found),
    }
}

fn read_client(cert: &Path, key: &Path) -> Result<ClientCert> {
    let chain = read_certificates(cert)?;
    let pem = read_bytes(key)?;
    let missing = || {
        format!(
            "{}: No private key in PEM form. One with a password isn't supported.",
            key.display()
        )
    };
    let der = PrivateKeyDer::from_pem_slice(&pem).map_err(|_| missing())?;
    CertifiedKey::from_der(chain.clone(), der, &aws_lc_rs::default_provider()).map_err(
        |error| {
            format!(
                "The certificate {} and the key {} can't be used together: {error}",
                cert.display(),
                key.display()
            )
        },
    )?;
    let chain: Vec<_> = chain
        .iter()
        .map(|der| Certificate::from_der(der).to_owned())
        .collect();
    let key = PrivateKey::from_pem(&pem).map_err(|_| missing())?;
    Ok(ClientCert::new_with_certs(&chain, key))
}
