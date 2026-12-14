use crate::error::{ArgoError, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use data_encoding::BASE32_NOPAD;
use ed25519_dalek::{
    pkcs8::{DecodePrivateKey, EncodePrivateKey},
    SigningKey, VerifyingKey,
};
use rand::rngs::OsRng;
use rcgen::{CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair};
use std::path::{Path, PathBuf};
use x509_parser::prelude::*;

/// Abstraction for persisting the device's Ed25519 private key securely.
/// On Windows this uses DPAPI (`CryptProtectData`); Android will plug in Keystore-wrapped storage.
pub trait KeyStore: Send + Sync {
    fn load_private_key_pkcs8(&self) -> Result<Option<Vec<u8>>>;
    fn save_private_key_pkcs8(&self, pkcs8_der: &[u8]) -> Result<()>;
}

pub struct FileKeyStore {
    data_dir: PathBuf,
}

impl FileKeyStore {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            data_dir: data_dir.as_ref().to_path_buf(),
        }
    }

    #[cfg(windows)]
    fn key_path(&self) -> PathBuf {
        self.data_dir.join("identity.key.dpapi")
    }

    #[cfg(not(windows))]
    fn key_path(&self) -> PathBuf {
        self.data_dir.join("identity.key")
    }
}

impl KeyStore for FileKeyStore {
    fn load_private_key_pkcs8(&self) -> Result<Option<Vec<u8>>> {
        let path = self.key_path();
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read(&path)?;
        #[cfg(windows)]
        {
            let plain = dpapi_unprotect(&raw)?;
            Ok(Some(plain))
        }
        #[cfg(not(windows))]
        {
            Ok(Some(raw))
        }
    }

    fn save_private_key_pkcs8(&self, pkcs8_der: &[u8]) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        #[cfg(windows)]
        let bytes = dpapi_protect(pkcs8_der)?;
        #[cfg(not(windows))]
        let bytes = pkcs8_der.to_vec();

        std::fs::write(self.key_path(), bytes)?;
        Ok(())
    }
}

#[cfg(windows)]
fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null_mut(),
            null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(ArgoError::Crypto(format!(
            "DPAPI CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(res)
}

#[cfg(windows)]
fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null_mut(),
            null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(ArgoError::Crypto(format!(
            "DPAPI CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(res)
}

#[derive(Clone)]
pub struct DeviceIdentity {
    pub device_id: String,
    pub display_id: String,
    pub signing_key: SigningKey,
    pub verifying_key: VerifyingKey,
    pub pkcs8_der: Vec<u8>,
    pub cert_der: Vec<u8>,
    pub cert_fp: String,
}

impl DeviceIdentity {
    pub fn load_or_create(data_dir: impl AsRef<Path>, key_store: &dyn KeyStore) -> Result<Self> {
        let data_dir = data_dir.as_ref();
        std::fs::create_dir_all(data_dir)?;

        let (signing_key, pkcs8_der) = match key_store.load_private_key_pkcs8()? {
            Some(bytes) => {
                let sk = SigningKey::from_pkcs8_der(&bytes)
                    .map_err(|e| ArgoError::Crypto(format!("invalid stored PKCS8 key: {e}")))?;
                (sk, bytes)
            }
            None => {
                let mut rng = OsRng;
                let sk = SigningKey::generate(&mut rng);
                let doc = sk
                    .to_pkcs8_der()
                    .map_err(|e| ArgoError::Crypto(format!("encode PKCS8 failed: {e}")))?;
                let bytes = doc.as_bytes().to_vec();
                key_store.save_private_key_pkcs8(&bytes)?;
                (sk, bytes)
            }
        };

        let verifying_key = signing_key.verifying_key();
        let pub_bytes = verifying_key.to_bytes();
        let device_id = derive_device_id(&pub_bytes);
        let display_id = format_device_id(&device_id);

        let cert_path = data_dir.join("identity.cert.der");
        let cert_der = if cert_path.exists() {
            let existing = std::fs::read(&cert_path)?;
            if verify_cert_matches_ed25519_pubkey(&existing, &pub_bytes, &device_id).is_ok() {
                existing
            } else {
                let generated = generate_self_signed_cert(&device_id, &pkcs8_der)?;
                std::fs::write(&cert_path, &generated)?;
                generated
            }
        } else {
            let generated = generate_self_signed_cert(&device_id, &pkcs8_der)?;
            std::fs::write(&cert_path, &generated)?;
            generated
        };

        let cert_fp = cert_fingerprint(&cert_der);

        Ok(Self {
            device_id,
            display_id,
            signing_key,
            verifying_key,
            pkcs8_der,
            cert_der,
            cert_fp,
        })
    }

    pub fn pubkey_b64(&self) -> String {
        B64.encode(self.verifying_key.to_bytes())
    }

    pub fn cert_der_b64(&self) -> String {
        B64.encode(&self.cert_der)
    }
}

pub fn derive_device_id(pubkey_32: &[u8; 32]) -> String {
    let hash = blake3::hash(pubkey_32);
    BASE32_NOPAD.encode(&hash.as_bytes()[..16])
}

pub fn format_device_id(device_id: &str) -> String {
    device_id
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("-")
}

pub fn cert_fingerprint(cert_der: &[u8]) -> String {
    hex::encode(blake3::hash(cert_der).as_bytes())
}

fn generate_self_signed_cert(device_id: &str, pkcs8_der: &[u8]) -> Result<Vec<u8>> {
    let pem_str = pem_encode_private_key(pkcs8_der);
    let key_pair = KeyPair::from_pem(&pem_str)
        .map_err(|e| ArgoError::Crypto(format!("rcgen KeyPair from_pem failed: {e}")))?;

    let mut params = CertificateParams::new(vec![device_id.to_string()])
        .map_err(|e| ArgoError::Crypto(format!("rcgen params failed: {e}")))?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, device_id);
    params.distinguished_name = dn;
    params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ServerAuth,
        ExtendedKeyUsagePurpose::ClientAuth,
    ];
    params.not_before = rcgen::date_time_ymd(2024, 1, 1);
    params.not_after = rcgen::date_time_ymd(2046, 1, 1);

    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| ArgoError::Crypto(format!("rcgen self_signed failed: {e}")))?;
    Ok(cert.der().to_vec())
}

fn pem_encode_private_key(pkcs8_der: &[u8]) -> String {
    let b64 = B64.encode(pkcs8_der);
    let mut out = String::from("-----BEGIN PRIVATE KEY-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END PRIVATE KEY-----\n");
    out
}

/// Verifies that `cert_der` contains `expected_pubkey` as its X.509 Ed25519 subject public key
/// and that `derive_device_id(expected_pubkey) == expected_device_id`.
pub fn verify_cert_matches_ed25519_pubkey(
    cert_der: &[u8],
    expected_pubkey: &[u8; 32],
    expected_device_id: &str,
) -> Result<()> {
    let derived = derive_device_id(expected_pubkey);
    if derived != expected_device_id {
        return Err(ArgoError::Crypto(format!(
            "device ID mismatch: expected {expected_device_id}, derived {derived}"
        )));
    }

    let (_, cert) = X509Certificate::from_der(cert_der)
        .map_err(|e| ArgoError::Crypto(format!("invalid X.509 certificate: {e}")))?;

    let spki_bytes = cert.public_key().subject_public_key.data.as_ref();
    if spki_bytes != expected_pubkey {
        return Err(ArgoError::Crypto(
            "certificate public key does not match claimed Ed25519 key".into(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn generates_and_reloads_identity_and_verifies_cert() {
        let dir = tempdir().unwrap();
        let ks = FileKeyStore::new(dir.path());
        let id1 = DeviceIdentity::load_or_create(dir.path(), &ks).unwrap();
        let id2 = DeviceIdentity::load_or_create(dir.path(), &ks).unwrap();

        assert_eq!(id1.device_id, id2.device_id);
        assert_eq!(id1.cert_der, id2.cert_der);
        assert_eq!(id1.cert_fp, id2.cert_fp);
        assert_eq!(id1.device_id.len(), 26);

        verify_cert_matches_ed25519_pubkey(
            &id1.cert_der,
            &id1.verifying_key.to_bytes(),
            &id1.device_id,
        )
        .unwrap();
    }
}
