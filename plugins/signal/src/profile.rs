//! Your own profile photo. libsignal-service writes a profile but not its photo
//! (`upload_versioned_profile` stops at "unimplemented"), so this writes the profile as it
//! is, with `avatar: true`, and uploads the photo where the server's answer says. The photo
//! is encrypted with your profile key as Signal-Android's ProfileCipherOutputStream does it:
//! AES-256-GCM, its nonce in front, which libsignal-service's `ProfileCipher` reads back.

use crate::signal::Mgr;
use aes_gcm::aead::Aead;
use aes_gcm::Aes256Gcm;
use base64::prelude::{Engine, BASE64_STANDARD};
use presage::libsignal_service::configuration::Endpoint;
use presage::libsignal_service::prelude::ProfileKey;
use presage::libsignal_service::profile_cipher::ProfileCipher;
use presage::libsignal_service::protocol::Aci;
use presage::libsignal_service::push_service::HttpAuthOverride;
use presage::libsignal_service::zkgroup;
use presage::proto::AvatarUploadAttributes;
use rand::RngCore;
use serde_json::{json, Value};

type R<T> = Result<T, String>;

fn failed(e: impl std::fmt::Display) -> String {
    format!("Signal: your profile photo: {e}")
}

/// The photo as the server keeps it: only someone with your profile key sees it.
fn encrypt(key: &ProfileKey, plain: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce);
    let ct = <Aes256Gcm as aes_gcm::KeyInit>::new(&key.get_bytes().into()).encrypt((&nonce).into(), plain).expect("AES-GCM encrypts");
    [nonce.as_slice(), &ct].concat()
}

/// Sets your profile photo (a JPEG); your name and about stay as they are.
pub async fn set_photo(m: &Mgr, jpeg: &[u8]) -> R<()> {
    let rd = m.registration_data();
    let aci = Aci::from(rd.service_ids.aci);
    let key = rd.profile_key();
    let now = m.clone().retrieve_profile().await.map_err(failed)?;
    // Signal's profile always has a name
    let name = now.name.ok_or_else(|| tr!("Give yourself a name first (/nick).").to_string())?;
    let cipher = ProfileCipher::new(key);
    let mut rng = rand::rng();
    let name = cipher.encrypt_name(name.as_ref(), &mut rng).map_err(failed)?;
    let about = cipher.encrypt_about(now.about.unwrap_or_default(), &mut rng).map_err(failed)?;
    let emoji = cipher.encrypt_emoji(now.about_emoji.unwrap_or_default(), &mut rng).map_err(failed)?;
    let version = String::from_utf8(zkgroup::serialize(&key.get_profile_key_version(aci))).map_err(failed)?;
    let body = json!({
        "version": version,
        "name": BASE64_STANDARD.encode(name),
        "about": BASE64_STANDARD.encode(about),
        "aboutEmoji": BASE64_STANDARD.encode(emoji),
        "avatar": true,
        "sameAvatar": false,
        "commitment": BASE64_STANDARD.encode(zkgroup::serialize(&key.get_commitment(aci))),
    });
    let mut push = crate::groups::identified(m)?;
    let r = push.request(reqwest::Method::PUT, Endpoint::service("/v1/profile"), HttpAuthOverride::NoOverride).map_err(failed)?.json(&body).send().await.map_err(failed)?;
    if !r.status().is_success() {
        return Err(failed(r.status()));
    }
    // where the photo goes: a form for Signal's CDN
    let form: Value = r.json().await.map_err(failed)?;
    let s = |k: &str| form[k].as_str().unwrap_or("").to_string();
    let attributes = AvatarUploadAttributes { key: s("key"), credential: s("credential"), acl: s("acl"), algorithm: s("algorithm"), date: s("date"), policy: s("policy"), signature: s("signature") };
    if attributes.key.is_empty() {
        return Err(failed("the server gave no place for it"));
    }
    push.upload_to_cdn0("", attributes.into(), "file".into(), std::io::Cursor::new(encrypt(&key, jpeg))).await.map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_photo_reads_back_with_the_profile_key() {
        let key = ProfileKey::create([5; 32]);
        let jpeg = [0xff, 0xd8, 1, 2, 3, 0xff, 0xd9];
        let blob = encrypt(&key, &jpeg);
        assert_eq!(blob.len(), 12 + jpeg.len() + 16);
        assert_eq!(ProfileCipher::new(key).decrypt_avatar(&blob).unwrap(), jpeg);
    }
}
