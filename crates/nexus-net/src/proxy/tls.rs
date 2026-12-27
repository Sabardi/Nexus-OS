//! Encryption between two NEXUS programs. The listener uses its own
//! certificate, and the other side accepts exactly that one, known by its
//! fingerprint, instead of trusting certificate authorities.

use std::sync::Arc;

use nexus_core::{secrets::Sensitive, Error, Result};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider},
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    CertificateError, ClientConfig, DigitallySignedStruct, ServerConfig, SignatureScheme,
};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};

/// A plain or encrypted connection.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub type Stream = Box<dyn Io>;

/// Certificate and private key of a listener, in one PEM text.
#[derive(Debug, Clone)]
pub struct Identity {
    pub pem: Sensitive,
    /// SHA-256 of the certificate, in hex.
    pub fingerprint: String,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let failed = |e: rcgen::Error| Error::internal(format!("cannot create a certificate: {e}"));
        let made = rcgen::generate_simple_self_signed(vec!["nexus".into()]).map_err(failed)?;
        let pem = format!("{}{}", made.cert.pem(), made.signing_key.serialize_pem());
        Ok(Self { fingerprint: fingerprint(made.cert.der()), pem: Sensitive::new(pem) })
    }
}

fn fingerprint(certificate: &CertificateDer) -> String {
    Sha256::digest(certificate.as_ref()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn provider() -> Result<Arc<CryptoProvider>> {
    CryptoProvider::get_default().cloned().ok_or_else(|| Error::internal("TLS is not initialised"))
}

pub(super) fn acceptor(pem: &Sensitive) -> Result<tokio_rustls::TlsAcceptor> {
    let unusable = || Error::internal("the stored certificate cannot be used");
    let bytes = pem.expose().as_bytes();
    let certificate = CertificateDer::from_pem_slice(bytes).map_err(|_| unusable())?;
    let key = PrivateKeyDer::from_pem_slice(bytes).map_err(|_| unusable())?;
    let config = ServerConfig::builder_with_provider(provider()?)
        .with_safe_default_protocol_versions()
        .map_err(|_| unusable())?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .map_err(|_| unusable())?;
    Ok(Arc::new(config).into())
}

/// Encrypt a connection to the server with this fingerprint, or fail.
pub(super) async fn connect(stream: TcpStream, fingerprint: &str) -> std::result::Result<Stream, String> {
    let provider = provider().map_err(|e| e.message)?;
    let pinned = Pinned { fingerprint: fingerprint.to_owned(), provider: provider.clone() };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pinned))
        .with_no_client_auth();
    let name = ServerName::try_from("nexus").map_err(|e| e.to_string())?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    connector.connect(name, stream).await.map(|stream| Box::new(stream) as Stream).map_err(|e| e.to_string())
}

#[derive(Debug)]
struct Pinned {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if fingerprint(certificate) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    // These prove that the server holds the private key of that certificate.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, certificate, signature, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, certificate, signature, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}
