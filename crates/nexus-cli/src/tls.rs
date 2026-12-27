//! Certificates for a controller that other computers connect to.

use std::path::Path;

use nexus_core::{config::create_private_dir, secrets::write_private_file, Error, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};

pub fn init(data_dir: &Path, hosts: Vec<String>) -> Result<()> {
    let dir = data_dir.join("tls");
    if dir.join("server.key").exists() {
        return Err(Error::conflict(format!("certificates already exist in {}", dir.display())));
    }
    create_private_dir(data_dir)?;
    create_private_dir(&dir)?;
    let (ca, server, key) = generate(hosts).map_err(|e| Error::invalid(format!("cannot create certificates: {e}")))?;
    std::fs::write(dir.join("ca.pem"), ca)?;
    std::fs::write(dir.join("server.pem"), server)?;
    write_private_file(&dir.join("server.key"), key.as_bytes())?;
    let show = |name: &str| dir.join(name).display().to_string().replace('\\', "/");
    println!(
        "Certificates created. Add this to config.toml:\n\n[server]\nhost = \"0.0.0.0\"\ntls_cert = \"{}\"\ntls_key = \"{}\"\nallowed_hosts = [\"<the host names above>\"]\n\nCopy {} to every node and to browsers that open the dashboard.",
        show("server.pem"),
        show("server.key"),
        show("ca.pem"),
    );
    Ok(())
}

/// The authority's private key is dropped after use: nobody can issue more
/// certificates with it, and there is nothing to protect afterwards.
fn generate(hosts: Vec<String>) -> std::result::Result<(String, String, String), rcgen::Error> {
    let mut ca = CertificateParams::new(Vec::new())?;
    ca.distinguished_name.push(DnType::CommonName, "NEXUS OS private CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_key = KeyPair::generate()?;
    let ca_certificate = ca.self_signed(&ca_key)?;
    let mut server = CertificateParams::new(hosts)?;
    server.distinguished_name.push(DnType::CommonName, "NEXUS OS controller");
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    server.use_authority_key_identifier_extension = true;
    let server_key = KeyPair::generate()?;
    let server_certificate = server.signed_by(&server_key, &Issuer::new(ca, ca_key))?;
    Ok((ca_certificate.pem(), server_certificate.pem(), server_key.serialize_pem()))
}
