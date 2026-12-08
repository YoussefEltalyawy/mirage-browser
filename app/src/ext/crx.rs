//! CRX3 packages from the Chrome Web Store: verify the package belongs to the requested
//! extension id, read its manifest, and unpack it as an "unpacked" extension whose manifest
//! carries the store public key (so the extension keeps its real Chrome Web Store id).

use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub struct Crx {
    pub id: String,
    pub public_key: Vec<u8>,
    pub zip: Vec<u8>,
}

/// Chrome extension ids are the first 16 bytes of sha256(public key), hex digits mapped to a–p.
pub fn id_from_key(key: &[u8]) -> String {
    Sha256::digest(key)[..16]
        .iter()
        .flat_map(|b| [b >> 4, b & 0xf])
        .map(|n| (b'a' + n) as char)
        .collect()
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Minimal protobuf reader: yields (field number, bytes) for length-delimited fields.
fn fields(mut buf: &[u8]) -> Vec<(u64, &[u8])> {
    let mut out = Vec::new();
    let varint = |buf: &mut &[u8]| -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let (&b, rest) = buf.split_first()?;
            *buf = rest;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    };
    while !buf.is_empty() {
        let Some(tag) = varint(&mut buf) else { break };
        match tag & 7 {
            0 => {
                if varint(&mut buf).is_none() {
                    break;
                }
            }
            2 => {
                let Some(len) = varint(&mut buf) else { break };
                let len = len as usize;
                if len > buf.len() {
                    break;
                }
                out.push((tag >> 3, &buf[..len]));
                buf = &buf[len..];
            }
            _ => break,
        }
    }
    out
}

/// Upper bounds for packages (store extensions are far smaller).
const MAX_CRX: usize = 200 * 1024 * 1024;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

/// RSASSA-PKCS1-v1_5 / SHA-256 signature check with the Windows crypto API.
pub(crate) fn verify_rsa_sha256(spki: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::*;
    let digest = Sha256::digest(message);
    unsafe {
        let mut info: *mut CERT_PUBLIC_KEY_INFO = std::ptr::null_mut();
        let mut len = 0u32;
        if CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_PUBLIC_KEY_INFO,
            spki,
            CRYPT_DECODE_ALLOC_FLAG,
            None,
            Some(&mut info as *mut _ as *mut core::ffi::c_void),
            &mut len,
        )
        .is_err()
        {
            return false;
        }
        let mut key = BCRYPT_KEY_HANDLE::default();
        let imported = CryptImportPublicKeyInfoEx2(X509_ASN_ENCODING, info, CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0), None, &mut key).is_ok();
        let _ = LocalFree(Some(HLOCAL(info as _)));
        if !imported {
            return false;
        }
        let pad = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
        let ok = BCryptVerifySignature(key, Some(&pad as *const _ as *const core::ffi::c_void), &digest, signature, BCRYPT_PAD_PKCS1).is_ok();
        let _ = BCryptDestroyKey(key);
        ok
    }
}

pub fn parse(bytes: &[u8]) -> Result<Crx, String> {
    if bytes.len() > MAX_CRX {
        return Err("package too large".into());
    }
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" {
        return Err("not a CRX package".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 3 {
        return Err(format!("unsupported CRX version {version}"));
    }
    let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let header = bytes.get(12..12 + header_len).ok_or("truncated CRX header")?;
    let zip = bytes[12 + header_len..].to_vec();
    // CrxFileHeader: 2 = sha256_with_rsa proofs, 3 = sha256_with_ecdsa, 10000 = signed_header_data.
    let header_fields = fields(header);
    let signed_data = header_fields.iter().find(|(n, _)| *n == 10000).map(|(_, d)| *d).ok_or("CRX has no signed data")?;
    let crx_id = fields(signed_data).into_iter().find(|(n, _)| *n == 1).map(|(_, id)| id.to_vec()).ok_or("CRX has no signed id")?;
    let expected: String = crx_id.iter().flat_map(|b| [b >> 4, b & 0xf]).map(|n| (b'a' + n) as char).collect();
    // The RSA proof whose key hashes to the signed id is the developer key; its signature must
    // cover "CRX3 SignedData\0" + len + signed_header_data + archive (the CRX3 format).
    let mut message = Vec::with_capacity(20 + signed_data.len() + zip.len());
    message.extend_from_slice(b"CRX3 SignedData\x00");
    message.extend_from_slice(&(signed_data.len() as u32).to_le_bytes());
    message.extend_from_slice(signed_data);
    message.extend_from_slice(&zip);
    let public_key = header_fields
        .iter()
        .filter(|(n, _)| *n == 2)
        .filter_map(|(_, proof)| {
            let f = fields(proof);
            let key = f.iter().find(|(n, _)| *n == 1)?.1;
            let sig = f.iter().find(|(n, _)| *n == 2)?.1;
            (id_from_key(key) == expected).then(|| (key.to_vec(), sig.to_vec()))
        })
        .find(|(key, sig)| verify_rsa_sha256(key, &message, sig))
        .map(|(key, _)| key)
        .ok_or("CRX signature is invalid")?;
    Ok(Crx { id: expected, public_key, zip })
}

fn archive(zip: &[u8]) -> Result<zip::ZipArchive<Cursor<&[u8]>>, String> {
    zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| format!("bad archive: {e}"))
}

fn read_file(zip: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut a = archive(zip).ok()?;
    let mut f = a.by_name(name).ok()?;
    let mut out = Vec::new();
    f.read_to_end(&mut out).ok()?;
    Some(out)
}

pub fn manifest(zip: &[u8]) -> Result<Value, String> {
    let bytes = read_file(zip, "manifest.json").ok_or("manifest.json missing")?;
    parse_manifest(&bytes)
}

pub fn manifest_from_dir(dir: &Path) -> Result<Value, String> {
    let bytes = std::fs::read(dir.join("manifest.json")).map_err(|_| "manifest.json missing")?;
    parse_manifest(&bytes)
}

fn parse_manifest(bytes: &[u8]) -> Result<Value, String> {
    // Manifests may start with a BOM.
    let text = String::from_utf8_lossy(bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("bad manifest: {e}"))
}

fn read_dir_file(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let relative = Path::new(name);
    if relative.is_absolute() || relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return None;
    }
    std::fs::read(dir.join(relative)).ok()
}

/// Resolves `__MSG_name__` strings using the default locale's messages.json.
pub fn localize(zip_or_dir: Source<'_>, manifest: &Value, text: &str) -> String {
    let Some(key) = text.strip_prefix("__MSG_").and_then(|t| t.strip_suffix("__")) else { return text.to_string() };
    let locale = manifest["default_locale"].as_str().unwrap_or("en");
    let path = format!("_locales/{locale}/messages.json");
    let bytes = match zip_or_dir {
        Source::Zip(z) => read_file(z, &path),
        Source::Dir(dir) => read_dir_file(dir, &path),
    };
    let Some(messages) = bytes.and_then(|b| serde_json::from_str::<Value>(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}')).ok()) else {
        return text.to_string();
    };
    let lower = key.to_lowercase();
    messages
        .as_object()
        .and_then(|m| m.iter().find(|(k, _)| k.to_lowercase() == lower))
        .and_then(|(_, v)| v["message"].as_str())
        .map_or_else(|| text.to_string(), str::to_owned)
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Zip(&'a [u8]),
    Dir(&'a Path),
}

/// Best icon path (largest up to 128px) from `icons` or the action's default icon.
pub fn icon_path(manifest: &Value) -> Option<String> {
    let pick = |v: &Value| -> Option<String> {
        if let Some(s) = v.as_str() {
            return Some(s.to_string());
        }
        let map = v.as_object()?;
        let mut sizes: Vec<(u32, &str)> = map.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?))).collect();
        sizes.sort();
        sizes.iter().rev().find(|(s, _)| *s <= 128).or(sizes.first()).map(|(_, p)| p.to_string())
    };
    let action = &manifest["action"];
    let action = if action.is_null() { &manifest["browser_action"] } else { action };
    pick(&manifest["icons"]).or_else(|| pick(&action["default_icon"]))
}

pub fn icon_data_url(source: Source<'_>, path: &str) -> Option<String> {
    let path = path.trim_start_matches('/');
    let bytes = match source {
        Source::Zip(z) => read_file(z, path)?,
        Source::Dir(dir) => read_dir_file(dir, path)?,
    };
    let mime = if path.ends_with(".svg") { "image/svg+xml" } else { "image/png" };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Extracts the package and writes the store key into the manifest.
pub fn unpack(crx: &Crx, dest: &Path) -> Result<(), String> {
    let mut a = archive(&crx.zip)?;
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..a.len() {
        let mut f = a.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { continue }; // rejects ../ paths
        let out = dest.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Stream with a hard cap: never trust the sizes an archive declares (zip bombs).
        let mut file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_UNPACKED {
                return Err("package expands beyond the size limit".into());
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
    }
    let mut m = manifest(&crx.zip)?;
    m["key"] = Value::String(base64::engine::general_purpose::STANDARD.encode(&crx.public_key));
    // Unpacked extensions must not carry the store's update/integrity metadata.
    if let Some(obj) = m.as_object_mut() {
        obj.remove("update_url");
    }
    let _ = std::fs::remove_dir_all(dest.join("_metadata"));
    std::fs::write(dest.join("manifest.json"), serde_json::to_vec_pretty(&m).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_mapping_matches_chrome() {
        // Known: the key below is not real; check the a–p mapping shape and determinism.
        let id = id_from_key(b"mirage");
        assert!(valid_id(&id));
        assert_eq!(id, id_from_key(b"mirage"));
        assert!(!valid_id("zzzz"));
    }

    #[test]
    fn parses_real_store_package_when_available() {
        // Uses a CRX downloaded during development, if present (skipped otherwise).
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.shots/ext/ddkjiahejlhfcafbddmgiahcphecmpfh.crx");
        let Ok(bytes) = std::fs::read(p) else { return };
        let crx = parse(&bytes).expect("parse");
        // Tampering with the archive must break the signature.
        let mut bad = bytes.clone();
        let last = bad.len() - 10;
        bad[last] ^= 0xff;
        assert!(parse(&bad).is_err());
        assert_eq!(crx.id, "ddkjiahejlhfcafbddmgiahcphecmpfh");
        assert_eq!(id_from_key(&crx.public_key), crx.id);
        let m = manifest(&crx.zip).unwrap();
        assert_eq!(m["manifest_version"], 3);
        assert!(localize(Source::Zip(&crx.zip), &m, m["name"].as_str().unwrap()).contains("uBlock"));
        assert!(icon_path(&m).is_some());
    }
}
