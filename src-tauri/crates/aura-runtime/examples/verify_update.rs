//! Offline release check. Never needs the private key or a network connection.
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::{env, error::Error, fs};

fn decode(value: &str) -> Result<String, Box<dyn Error>> {
    Ok(String::from_utf8(STANDARD.decode(value.trim())?)?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let file = args.next().ok_or("missing installer")?;
    let sig = args.next().ok_or("missing detached signature")?;
    let pubkey = args.next().ok_or("missing public key")?;
    let version = args
        .next()
        .ok_or("missing version")?
        .into_string()
        .map_err(|_| "invalid version")?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let mut bytes = fs::read(file)?;
    let key = PublicKey::decode(&decode(&fs::read_to_string(pubkey)?)?)?;
    let signature = Signature::decode(&decode(&fs::read_to_string(sig)?)?)?;
    key.verify(&bytes, &signature, true)?;
    let mut versions = signature
        .trusted_comment()
        .split('\t')
        .filter_map(|v| v.strip_prefix("version:"));
    if versions.next() != Some(version.as_str()) || versions.next().is_some() {
        return Err("signature has no matching release version".into());
    }
    *bytes.first_mut().ok_or("empty installer")? ^= 1;
    if key.verify(&bytes, &signature, true).is_ok() {
        return Err("modified bytes unexpectedly verified".into());
    }
    Ok(())
}
