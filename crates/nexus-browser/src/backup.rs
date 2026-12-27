//! Encrypted profile backups: a compressed tar stream sealed in 1 MiB chunks.

use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
};

use chacha20poly1305::{
    aead::stream::{DecryptorBE32, EncryptorBE32},
    KeyInit, XChaCha20Poly1305,
};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use nexus_core::{config::create_private_dir, secrets::random_bytes, Error, Result};

const MAGIC: &[u8; 8] = b"NXBAK\x01\r\n";
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;

/// Rebuildable data and lock files that do not belong in a backup or clone.
const SKIPPED: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "ShaderCache",
    "GrShaderCache",
    "GraphiteDawnCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "component_crx_cache",
    "extensions_crx_cache",
    "Crashpad",
    "BrowserMetrics",
    "cache2",
    "startupCache",
    "SingletonLock",
    "SingletonCookie",
    "SingletonSocket",
    "DevToolsActivePort",
    "lockfile",
    "parent.lock",
    ".parentlock",
    "lock",
];

struct SealingWriter<W: Write> {
    inner: W,
    encryptor: Option<EncryptorBE32<XChaCha20Poly1305>>,
    buffer: Vec<u8>,
}

impl<W: Write> SealingWriter<W> {
    fn new(mut inner: W, key: &[u8; 32]) -> io::Result<Self> {
        let nonce = random_bytes::<19>();
        inner.write_all(MAGIC)?;
        inner.write_all(&nonce)?;
        let encryptor = EncryptorBE32::from_aead(XChaCha20Poly1305::new(key.into()), nonce.as_slice().into());
        Ok(Self { inner, encryptor: Some(encryptor), buffer: Vec::with_capacity(CHUNK) })
    }

    /// The last chunk is marked, so a truncated file is detected.
    fn finish(mut self) -> io::Result<W> {
        let encryptor = self.encryptor.take().ok_or_else(sealed)?;
        let last = encryptor.encrypt_last(self.buffer.as_slice()).map_err(|_| sealed())?;
        self.inner.write_all(&last)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

fn sealed() -> io::Error {
    io::Error::other("backup encryption failed")
}

impl<W: Write> Write for SealingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // Flush only when more data follows: the final chunk needs its own marker.
        if self.buffer.len() == CHUNK {
            let encryptor = self.encryptor.as_mut().ok_or_else(sealed)?;
            let chunk = encryptor.encrypt_next(self.buffer.as_slice()).map_err(|_| sealed())?;
            self.inner.write_all(&chunk)?;
            self.buffer.clear();
        }
        let count = data.len().min(CHUNK - self.buffer.len());
        self.buffer.extend_from_slice(&data[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct OpeningReader<R: Read> {
    inner: R,
    decryptor: Option<DecryptorBE32<XChaCha20Poly1305>>,
    pending: Vec<u8>,
    plain: Vec<u8>,
    position: usize,
}

impl<R: Read> OpeningReader<R> {
    fn new(mut inner: R, key: &[u8; 32]) -> Result<Self> {
        let mut header = [0; 27];
        inner.read_exact(&mut header).map_err(|_| Error::invalid("this is not a NEXUS backup"))?;
        if header[..8] != MAGIC[..] {
            return Err(Error::invalid("this is not a NEXUS backup"));
        }
        let decryptor = DecryptorBE32::from_aead(XChaCha20Poly1305::new(key.into()), header[8..].into());
        let pending = read_up_to(&mut inner, CHUNK + TAG)?;
        Ok(Self { inner, decryptor: Some(decryptor), pending, plain: Vec::new(), position: 0 })
    }
}

fn read_up_to(reader: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut chunk = Vec::with_capacity(limit);
    reader.take(limit as u64).read_to_end(&mut chunk)?;
    Ok(chunk)
}

impl<R: Read> Read for OpeningReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let damaged =
            || io::Error::new(io::ErrorKind::InvalidData, "the backup is damaged or was made with another master key");
        while self.position == self.plain.len() {
            let Some(mut decryptor) = self.decryptor.take() else { return Ok(0) };
            let next = read_up_to(&mut self.inner, CHUNK + TAG)?;
            self.plain = if next.is_empty() {
                decryptor.decrypt_last(self.pending.as_slice()).map_err(|_| damaged())?
            } else {
                let plain = decryptor.decrypt_next(self.pending.as_slice()).map_err(|_| damaged())?;
                self.decryptor = Some(decryptor);
                plain
            };
            self.pending = next;
            self.position = 0;
        }
        let count = out.len().min(self.plain.len() - self.position);
        out[..count].copy_from_slice(&self.plain[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

/// Visit files and folders worth keeping. Links are skipped.
fn walk(root: &Path, relative: &Path, visit: &mut impl FnMut(&Path, bool) -> io::Result<()>) -> io::Result<()> {
    for entry in std::fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if SKIPPED.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let path = relative.join(&name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            visit(&path, true)?;
            walk(root, &path, visit)?;
        } else if kind.is_file() {
            visit(&path, false)?;
        }
    }
    Ok(())
}

/// Write a backup of a stopped profile. A failed backup leaves no file behind.
pub fn create(profile_dir: &Path, target: &Path, key: &[u8; 32]) -> Result<u64> {
    let partial = target.with_extension("partial");
    let write = || -> io::Result<u64> {
        let sealing = SealingWriter::new(BufWriter::new(File::create(&partial)?), key)?;
        let mut archive = tar::Builder::new(GzEncoder::new(sealing, Compression::fast()));
        walk(profile_dir, Path::new(""), &mut |path, is_dir| {
            if is_dir {
                archive.append_dir(path, profile_dir.join(path))
            } else {
                archive.append_path_with_name(profile_dir.join(path), path)
            }
        })?;
        let file = archive.into_inner()?.finish()?.finish()?.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        let size = file.metadata()?.len();
        drop(file);
        std::fs::rename(&partial, target)?;
        Ok(size)
    };
    write().map_err(|error| {
        let _ = std::fs::remove_file(&partial);
        Error::internal(format!("the backup failed: {error}"))
    })
}

/// Replace a stopped profile with the content of a backup. The current data is
/// put back if anything goes wrong.
pub fn restore(source: &Path, profile_dir: &Path, key: &[u8; 32]) -> Result<()> {
    let incoming = profile_dir.with_extension("incoming");
    let previous = profile_dir.with_extension("previous");
    remove_if_present(&incoming)?;
    create_private_dir(&incoming)?;
    let unpack = || -> Result<()> {
        let reader = OpeningReader::new(BufReader::new(File::open(source)?), key)?;
        // `unpack` refuses entries that point outside the folder.
        let mut archive = tar::Archive::new(GzDecoder::new(reader));
        archive.set_preserve_mtime(true);
        archive.unpack(&incoming).map_err(|e| {
            use std::error::Error as _;
            let cause = e.source().map_or_else(|| e.to_string(), ToString::to_string);
            Error::invalid(format!("the backup cannot be restored: {cause}"))
        })?;
        // Read to the end, so that a missing tail is noticed.
        io::copy(&mut archive.into_inner(), &mut io::sink())
            .map_err(|e| Error::invalid(format!("the backup cannot be restored: {e}")))?;
        Ok(())
    };
    if let Err(error) = unpack() {
        remove_if_present(&incoming)?;
        return Err(error);
    }
    remove_if_present(&previous)?;
    let had_data = profile_dir.exists();
    if had_data {
        std::fs::rename(profile_dir, &previous)?;
    }
    if let Err(error) = std::fs::rename(&incoming, profile_dir) {
        if had_data {
            std::fs::rename(&previous, profile_dir)?;
        }
        return Err(error.into());
    }
    remove_if_present(&previous)
}

/// Copy a stopped profile's data into a new folder.
pub fn copy_profile(from: &Path, to: &Path) -> Result<()> {
    create_private_dir(to)?;
    if !from.exists() {
        return Ok(());
    }
    walk(from, Path::new(""), &mut |path, is_dir| {
        if is_dir {
            std::fs::create_dir_all(to.join(path))
        } else {
            std::fs::copy(from.join(path), to.join(path)).map(|_| ())
        }
    })?;
    Ok(())
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        std::fs::create_dir_all(profile.join("Default/Cache")).unwrap();
        std::fs::write(profile.join("Default/Cookies"), b"secret-cookie").unwrap();
        std::fs::write(profile.join("Default/Cache/big"), b"cache").unwrap();
        // Incompressible and larger than one chunk.
        let mut noise = vec![0u8; CHUNK * 2 + 77];
        for part in noise.chunks_mut(32) {
            part.copy_from_slice(&random_bytes::<32>()[..part.len()]);
        }
        std::fs::write(profile.join("blob"), noise).unwrap();
        (dir, profile)
    }

    #[test]
    fn round_trip_is_encrypted_and_skips_caches() {
        let (dir, profile) = sample();
        let file = dir.path().join("a.nxbak");
        create(&profile, &file, &[1; 32]).unwrap();
        let raw = std::fs::read(&file).unwrap();
        assert!(!raw.windows(13).any(|w| w == b"secret-cookie"));
        let blob = std::fs::read(profile.join("blob")).unwrap();
        std::fs::write(profile.join("Default/Cookies"), b"changed").unwrap();
        restore(&file, &profile, &[1; 32]).unwrap();
        assert_eq!(std::fs::read(profile.join("Default/Cookies")).unwrap(), b"secret-cookie");
        assert_eq!(std::fs::read(profile.join("blob")).unwrap(), blob);
        assert!(!profile.join("Default/Cache").exists());
    }

    #[test]
    fn damage_wrong_key_and_truncation_keep_current_data() {
        let (dir, profile) = sample();
        let file = dir.path().join("a.nxbak");
        create(&profile, &file, &[1; 32]).unwrap();
        let good = std::fs::read(&file).unwrap();
        assert!(restore(&file, &profile, &[2; 32]).is_err());
        let mut flipped = good.clone();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 1;
        for bad in [flipped, good[..27 + CHUNK + TAG].to_vec(), good[..good.len() - 1].to_vec(), b"zip".to_vec()] {
            std::fs::write(&file, bad).unwrap();
            assert!(restore(&file, &profile, &[1; 32]).is_err());
            assert_eq!(std::fs::read(profile.join("Default/Cookies")).unwrap(), b"secret-cookie");
        }
    }

    #[test]
    fn copies_without_caches() {
        let (dir, profile) = sample();
        let copy = dir.path().join("copy");
        copy_profile(&profile, &copy).unwrap();
        assert!(copy.join("Default/Cookies").exists() && !copy.join("Default/Cache").exists());
        copy_profile(&dir.path().join("missing"), &dir.path().join("empty")).unwrap();
    }
}
