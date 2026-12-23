//! Managing a group (Signal's groups v2): making one, joining one by its invite link, its
//! name, description, members, admins, the disappearing-messages timer and the invite link,
//! and the changes others make, as text.
//!
//! presage reads groups but doesn't change them, so this builds libsignal-service's
//! GroupsManager itself, with the account's own credentials. A change goes to the group
//! server, which checks that you may make it; the store then gets the group's new state, and
//! an empty message at the new revision tells the members' devices to fetch it (presage puts
//! the store's revision on a group message and never a signed change; Signal's apps fetch a
//! group whose revision went up).

use crate::signal::Mgr;
use base64::prelude::{Engine, BASE64_STANDARD};
use presage::libsignal_service::configuration::{Endpoint, ServiceConfiguration, ServiceCredentials, SignalServers};
use presage::libsignal_service::content::ContentBody;
use presage::libsignal_service::groups_v2::{
    decrypt_group, AccessControl, AccessRequired, GroupChange, GroupInviteLink, GroupJoinInfo, GroupMemberCandidate, GroupOperations, GroupsManager, InMemoryCredentialsCache, Role,
};
use presage::libsignal_service::prelude::{phonenumber, GroupMasterKey, GroupSecretParams, ProfileKey, ProtobufMessage};
use presage::libsignal_service::protocol::{Aci, ServiceId, E164};
use presage::libsignal_service::push_service::{HttpAuthOverride, PushService};
use presage::libsignal_service::zkgroup::{self, profiles::ExpiringProfileKeyCredential, ServerPublicParams, Timestamp};
use rand::RngCore;
use presage::libsignal_service::websocket::Unidentified;
use presage::proto::group_change::{actions, Actions};
use presage::proto::{DataMessage, GroupContextV2, MemberBanned};
use presage::store::ContentsStore;

type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    format!("Signal: {e}")
}

/// The account's password: only in the registration data's serialised form.
pub fn password(m: &Mgr) -> R<String> {
    serde_json::to_value(m.registration_data()).ok().and_then(|v| v["password"].as_str().map(String::from)).ok_or_else(|| "Signal: no password in the registration".to_string())
}

/// The chat server over HTTP with the account's own credentials (as this device). Not a
/// second identified websocket: the server keeps one per device, and presage receives on it.
pub(crate) fn identified(m: &Mgr) -> R<PushService> {
    let rd = m.registration_data();
    let phone = rd.phone_number.format().mode(phonenumber::Mode::E164).to_string();
    let credentials = ServiceCredentials {
        aci: Some(rd.service_ids.aci),
        pni: Some(rd.service_ids.pni),
        phonenumber: phone.parse::<E164>().map_err(|_| format!("Signal: not a phone number: {phone}"))?,
        password: Some(password(m)?),
        device_id: Some(m.device_id()),
    };
    Ok(PushService::new(SignalServers::Production, Some(credentials), "MultiZilla"))
}

fn server_params() -> ServerPublicParams {
    ServiceConfiguration::from(SignalServers::Production).zkgroup_server_public_params
}

/// libsignal-service's GroupsManager, as presage builds it for itself.
async fn manager(m: &Mgr) -> R<GroupsManager<InMemoryCredentialsCache>> {
    let rd = m.registration_data();
    let identified = identified(m)?;
    let mut unidentified = PushService::new(SignalServers::Production, None, "MultiZilla");
    let ws = unidentified.ws::<Unidentified>("/v1/websocket/", "/v1/keepalive", &[], None).await.map_err(err)?;
    Ok(GroupsManager::new(rd.service_ids.clone(), identified, ws, InMemoryCredentialsCache::default(), server_params()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The path that asks the server for someone's profile key credential.
fn credential_path(aci: Aci, version: &str, request: &[u8]) -> String {
    format!("/v1/profile/{}/{version}/{}?credentialType=expiringProfileKey", aci.service_id_string(), hex(request))
}

/// Proof of someone's profile key that the group server takes, to add them (or yourself) to a
/// group as a full member. Only with their profile key, which you have from their messages.
async fn credential(m: &Mgr, aci: Aci, key: ProfileKey) -> R<ExpiringProfileKeyCredential> {
    let params = server_params();
    let mut randomness = [0u8; 32];
    rand::rng().fill_bytes(&mut randomness);
    let context = params.create_profile_key_credential_request_context(randomness, aci, key);
    let version = String::from_utf8(zkgroup::serialize(&key.get_profile_key_version(aci))).map_err(err)?;
    let path = credential_path(aci, &version, &zkgroup::serialize(&context.get_request()));
    let who = aci.service_id_string();
    let response = identified(m)?
        .request(reqwest::Method::GET, Endpoint::service(path), HttpAuthOverride::NoOverride)
        .map_err(err)?
        .send()
        .await
        .map_err(|e| format!("Signal: the profile of {who}: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Signal: the profile of {who}: {}", response.status()));
    }
    let body: serde_json::Value = response.json().await.map_err(|e| format!("Signal: the profile of {who}: {e}"))?;
    let bytes = body["credential"].as_str().and_then(|c| BASE64_STANDARD.decode(c).ok()).ok_or_else(|| format!("Signal: no credential in the profile of {who}"))?;
    let response = zkgroup::deserialize(&bytes).map_err(|_| format!("Signal: a credential that doesn't read, in the profile of {who}"))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    params.receive_expiring_profile_key_credential(&context, &response, Timestamp::from_epoch_seconds(now)).map_err(|_| format!("Signal: the credential of {who} doesn't check out"))
}

/// Someone's credential, if you have their profile key and the server gives it.
async fn credential_of(m: &Mgr, aci: Aci) -> Option<ExpiringProfileKeyCredential> {
    let key = m.store().profile_key(&ServiceId::from(aci)).await.ok().flatten()?;
    match credential(m, aci, key).await {
        Ok(c) => Some(c),
        Err(e) => {
            log::warn!("{e}");
            None
        }
    }
}

/// The empty group message at the group's revision in the store, after which the members'
/// devices fetch the group (see the top of this file).
async fn tell_members(m: &Mgr, key: [u8; 32]) {
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let dm = DataMessage { timestamp: Some(ts), group_v2: Some(GroupContextV2 { master_key: Some(key.to_vec()), revision: None, group_change: None }), ..Default::default() };
    let mut mm = m.clone();
    if let Err(e) = mm.send_message_to_group(&key, ContentBody::DataMessage(dm), ts).await {
        log::warn!("signal: telling the group about the change: {e}");
    }
}

/// Fetches a group's state from the server into the store.
async fn refresh(m: &Mgr, gm: &mut GroupsManager<InMemoryCredentialsCache>, key: [u8; 32]) -> R<()> {
    let g = gm.fetch_encrypted_group(&mut rand::rng(), &key).await.map_err(err)?;
    let g = decrypt_group(&key, g).map_err(err)?;
    m.store().save_group(key, g).await.map_err(err)
}

/// A new group, with you as its admin: the people whose profile key you have join it at once,
/// the others are invited (as Signal does). Gives its key and how many were invited.
pub async fn create(m: &Mgr, title: &str, description: Option<&str>, people: &[Aci]) -> R<([u8; 32], usize)> {
    let me = Aci::from(m.registration_data().service_ids.aci);
    let mut rng = rand::rng();
    let mut key = [0u8; 32];
    rng.fill_bytes(&mut key);
    let mine = credential(m, me, m.registration_data().profile_key()).await?;
    let mut candidates = vec![];
    for aci in people.iter().filter(|a| **a != me) {
        candidates.push(GroupMemberCandidate { service_id: ServiceId::from(*aci), credential: credential_of(m, *aci).await });
    }
    let invited = candidates.iter().filter(|c| c.credential.is_none()).count();
    // as Signal's apps make a group: members change its name and add people, no link yet
    let access = AccessControl { attributes: AccessRequired::Member, members: AccessRequired::Member, add_from_invite_link: AccessRequired::Unsatisfiable, member_label: AccessRequired::Member };
    let group = operations(&key)
        .encrypt_group_with_credentials(title, description, None, Some(&access), &mine, &candidates, &server_params(), String::new(), &mut rng)
        .map_err(|e| err(format!("{e:?}")))?;
    let mut gm = manager(m).await?;
    gm.create_group(&mut rng, &key, group).await.map_err(err)?;
    refresh(m, &mut gm, key).await?;
    tell_members(m, key).await;
    Ok((key, invited))
}

/// The group server's answer to /v1/groups/token: the proof of membership a group call's
/// server (the SFU) takes.
#[derive(Clone, PartialEq, prost::Message)]
struct GroupExternalCredential {
    #[prost(string, tag = "1")]
    token: String,
}

/// What a group call needs from the group: the proof that you are a member (for the SFU),
/// and every member as (their uuid, their id encrypted with the group's key), with which
/// RingRTC tells who is who in the call.
pub async fn call_access(m: &Mgr, key: [u8; 32]) -> R<(Vec<u8>, Vec<(Vec<u8>, Vec<u8>)>)> {
    let params = GroupSecretParams::derive_from_master_key(GroupMasterKey::new(key));
    let mut gm = manager(m).await?;
    let auth = gm.get_authorization_for_today(&mut rand::rng(), params).await.map_err(|e| format!("Signal: the group call's credentials: {e}"))?;
    let response = identified(m)?
        .request(reqwest::Method::GET, Endpoint::storage("/v1/groups/token"), HttpAuthOverride::Identified(auth))
        .map_err(err)?
        .send()
        .await
        .map_err(|e| format!("Signal: the group call's credentials: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Signal: the group call's credentials: {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| format!("Signal: the group call's credentials: {e}"))?;
    let token = <GroupExternalCredential as prost::Message>::decode(bytes.as_ref()).map_err(|e| format!("Signal: the group call's credentials: {e}"))?.token;
    let group = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
    let members = group.members.iter().map(|mb| (mb.aci.service_id_binary(), zkgroup::serialize(&params.encrypt_service_id(ServiceId::from(mb.aci))))).collect();
    Ok((token.into_bytes(), members))
}

/// What an invite link shows of its group before you join.
pub async fn link_info(m: &Mgr, url: &str) -> R<(GroupInviteLink, GroupJoinInfo)> {
    let link = GroupInviteLink::parse(url).ok_or_else(|| tr!("That is not a Signal group link (https://signal.group/#…).").to_string())?;
    let info = manager(m).await?.group_join_info(&mut rand::rng(), &link).await.map_err(|e| format!("Signal: the group of that link: {e}"))?;
    Ok((link, info))
}

/// Joining by an invite link: in at once where the link lets anyone in, or a request that an
/// admin approves. Gives the group's key and whether you are in.
pub async fn join(m: &Mgr, url: &str) -> R<([u8; 32], bool)> {
    let (link, info) = link_info(m, url).await?;
    let key = link.master_key;
    let me = Aci::from(m.registration_data().service_ids.aci);
    if m.store().group(key).await.ok().flatten().is_some_and(|g| g.is_member(&me)) {
        return Ok((key, true));
    }
    if info.pending_admin_approval {
        return Ok((key, false));
    }
    let mine = credential(m, me, m.registration_data().profile_key()).await?;
    let ops = operations(&key);
    let params = server_params();
    let mut a = Actions { version: info.version + 1, ..Default::default() };
    let joins = match info.add_from_invite_link {
        AccessRequired::Any => {
            a.add_members.push(ops.build_join_from_invite_link_action(&mine, &params));
            true
        }
        AccessRequired::Administrator => {
            a.add_members_pending_admin_approval.push(ops.build_request_to_join_action(&mine, &params));
            false
        }
        _ => return Err(tr!("That group link is turned off.").to_string()),
    };
    let mut gm = manager(m).await?;
    gm.modify_group_from_invite_link(&mut rand::rng(), &link, a).await.map_err(|e| format!("Signal: joining “{}”: {e}", info.title))?;
    if joins {
        refresh(m, &mut gm, key).await?;
        tell_members(m, key).await;
    }
    Ok((key, joins))
}

pub fn operations(key: &[u8; 32]) -> GroupOperations {
    GroupOperations::new(GroupSecretParams::derive_from_master_key(GroupMasterKey::new(*key)))
}

/// What a change does, built from the group's operations (which encrypt its parts).
pub enum Change {
    Title(String),
    Description(String),
    Timer(u32),
    Remove(Aci),
    Ban(Aci, bool),
    Unban(Aci),
    Role(Aci, bool),
    Invite(Vec<Aci>),
    Leave,
    NewLink,
    /// a JPEG (see `photo`)
    Photo(Vec<u8>),
}

/// A picture as a group photo: at most 640 by 640, as JPEG (Signal's apps make theirs 512).
pub fn photo(path: &std::path::Path) -> R<Vec<u8>> {
    let name = path.display();
    let img = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| format!("{name}: {e}"))?;
    let img = img.decode().map_err(|e| format!("{name}: {e}"))?;
    let img = if img.width() > 640 || img.height() > 640 { img.thumbnail(640, 640) } else { img };
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut out, image::ImageFormat::Jpeg).map_err(|e| format!("{name}: {e}"))?;
    Ok(out.into_inner())
}

/// Makes a change to a group, saves its new state and tells the members. Gives the invite
/// link for `Change::NewLink`.
pub async fn change(m: &Mgr, key: [u8; 32], what: Change) -> R<Option<String>> {
    let me = Aci::from(m.registration_data().service_ids.aci);
    // people whose profile key you have join at once; the others are invited
    let mut credentials = std::collections::HashMap::new();
    if let Change::Invite(list) = &what {
        for who in list {
            if let Some(c) = credential_of(m, *who).await {
                credentials.insert(*who, c);
            }
        }
    }
    let mut group = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
    let ops = operations(&key);
    let mut rng = rand::rng();
    let mut a = Actions { version: group.revision + 1, ..Default::default() };
    let enc = |e: presage::libsignal_service::groups_v2::GroupDecodingError| err(format!("{e:?}"));
    let mut link = None;
    let mut gm = manager(m).await?;
    match &what {
        Change::Title(t) => a.modify_title = Some(ops.build_modify_title_action(t, &mut rng)),
        Change::Description(d) => a.modify_description = Some(ops.build_modify_description_action(d, &mut rng)),
        Change::Timer(s) => a.modify_disappearing_message_timer = Some(ops.build_modify_disappearing_messages_timer_action(*s, &mut rng)),
        Change::Remove(who) => a.delete_members.push(ops.build_remove_member_action(*who).map_err(enc)?),
        Change::Leave => a.delete_members.push(ops.build_remove_member_action(me).map_err(enc)?),
        Change::Ban(who, member) => {
            // the encrypted id is the same as for removing them
            let removed = ops.build_remove_member_action(*who).map_err(enc)?;
            a.add_members_banned.push(actions::AddMemberBannedAction { added: Some(MemberBanned { user_id: removed.deleted_user_id.clone(), timestamp: 0 }) });
            if *member {
                a.delete_members.push(removed);
            }
        }
        Change::Unban(who) => {
            let removed = ops.build_remove_member_action(*who).map_err(enc)?;
            a.delete_members_banned.push(actions::DeleteMemberBannedAction { deleted_user_id: removed.deleted_user_id });
        }
        Change::Role(who, admin) => a.modify_member_roles.push(ops.build_modify_member_role_action(*who, if *admin { Role::Administrator } else { Role::Default }).map_err(enc)?),
        // invited: they join once they accept, as when the phone adds someone whose profile it
        // doesn't have yet
        Change::Invite(list) => {
            for who in list {
                match credentials.get(who) {
                    Some(c) => a.add_members.push(ops.build_add_member_action_with_credential(c, Role::Default, &server_params())),
                    None => a.add_members_pending_profile_key.push(ops.build_add_pending_member_action(ServiceId::from(*who), me, Role::Default).map_err(enc)?),
                }
            }
        }
        // a new link (the old one stops working), with which anyone can join
        Change::NewLink => {
            let password = GroupInviteLink::new_password(&mut rng);
            link = Some(GroupInviteLink { master_key: key, password: password.clone() }.to_url());
            a.modify_invite_link_password = Some(ops.build_modify_invite_link_password_action(password));
            let off = group.access_control.as_ref().is_none_or(|c| matches!(c.add_from_invite_link, AccessRequired::Unsatisfiable | AccessRequired::Unknown));
            if off {
                a.modify_add_from_invite_link_access = Some(ops.build_modify_invite_link_access_action(AccessRequired::Any));
            }
        }
        // encrypted with the group's key, on Signal's CDN; the change names it
        Change::Photo(jpeg) => {
            let path = gm.upload_avatar(&mut rng, &key, jpeg).await.map_err(|e| format!("Signal: uploading the group photo: {e}"))?;
            a.modify_avatar = Some(ops.build_modify_avatar_action(path));
        }
    }
    gm.modify_group(&mut rng, &key, a).await.map_err(err)?;
    let store = m.store();
    // the new state: from the server, or (after leaving, when it no longer gives it) the old
    // one without you
    match gm.fetch_encrypted_group(&mut rng, &key).await.map_err(err).and_then(|g| decrypt_group(&key, g).map_err(err)) {
        Ok(g) => store.save_group(key, g).await.map_err(err)?,
        Err(e) => {
            if !matches!(what, Change::Leave) {
                return Err(e);
            }
            group.revision += 1;
            group.members.retain(|mb| mb.aci != me);
            store.save_group(key, group).await.map_err(err)?;
        }
    }
    tell_members(m, key).await;
    if matches!(what, Change::Leave) {
        let _ = store.mark_group_left(key).await;
    }
    Ok(link)
}

/// The group's invite link, when it has one that works.
pub fn link_of(key: &[u8; 32], g: &presage::model::groups::Group) -> Option<String> {
    let on = g.access_control.as_ref().is_some_and(|c| matches!(c.add_from_invite_link, AccessRequired::Any | AccessRequired::Administrator));
    (on && !g.invite_link_password.is_empty()).then(|| GroupInviteLink { master_key: *key, password: g.invite_link_password.clone() }.to_url())
}

/// A signed change that came with a group message, as the line Signal shows for it:
/// (who made it, what they did).
pub fn change_text(key: &[u8; 32], bytes: &[u8], name: &dyn Fn(&ServiceId) -> String) -> Option<(String, String)> {
    let proto = presage::proto::GroupChange::decode(bytes).ok()?;
    let changes = operations(key).decrypt_group_change(proto).ok()?;
    let editor = ServiceId::from(changes.editor);
    let is_editor = |s: &ServiceId| *s == editor;
    let mut parts: Vec<String> = vec![];
    for c in &changes.changes {
        let t = match c {
            GroupChange::NewMember(mb) if is_editor(&ServiceId::from(mb.aci)) => "joined the group".to_string(),
            GroupChange::NewMember(mb) => format!("added {}", name(&ServiceId::from(mb.aci))),
            GroupChange::DeleteMember(aci) if is_editor(&ServiceId::from(*aci)) => "left the group".to_string(),
            GroupChange::DeleteMember(aci) => format!("removed {}", name(&ServiceId::from(*aci))),
            GroupChange::ModifyMemberRole { aci, role: Role::Administrator } => format!("made {} an admin", name(&ServiceId::from(*aci))),
            GroupChange::ModifyMemberRole { aci, .. } => format!("removed {} as admin", name(&ServiceId::from(*aci))),
            GroupChange::NewPendingMember(p) => format!("invited {}", name(&p.address)),
            GroupChange::DeletePendingMember(s) if is_editor(s) => "declined the invitation".to_string(),
            GroupChange::DeletePendingMember(s) => format!("withdrew the invitation of {}", name(s)),
            GroupChange::PromotePendingMember { .. } => "accepted the invitation".to_string(),
            GroupChange::Title(t) => format!("changed the group name to “{t}”"),
            GroupChange::Description(Some(_)) => "changed the group description".to_string(),
            GroupChange::Description(None) => "removed the group description".to_string(),
            GroupChange::Avatar(_) => "changed the group photo".to_string(),
            GroupChange::Timer(Some(t)) if t.duration > 0 => format!("set disappearing messages to {}", crate::signal::span(t.duration)),
            GroupChange::Timer(_) => "turned disappearing messages off".to_string(),
            GroupChange::InviteLinkAccess(AccessRequired::Unsatisfiable) => "turned the group link off".to_string(),
            GroupChange::InviteLinkAccess(_) | GroupChange::InviteLinkPassword(_) => "changed the group link".to_string(),
            GroupChange::NewRequestingMember(_) => "asked to join".to_string(),
            GroupChange::PromoteRequestingMember { aci, .. } => format!("let {} join", name(&ServiceId::from(*aci))),
            GroupChange::DeleteRequestingMember(aci) if is_editor(&ServiceId::from(*aci)) => "withdrew the request to join".to_string(),
            GroupChange::DeleteRequestingMember(aci) => format!("turned down the request of {}", name(&ServiceId::from(*aci))),
            GroupChange::AnnouncementOnly(true) => "let only admins send messages".to_string(),
            GroupChange::AnnouncementOnly(false) => "let everyone send messages".to_string(),
            GroupChange::AddBannedMember(b) => format!("banned {}", name(&b.user_id)),
            GroupChange::DeleteBannedMember(s) => format!("unbanned {}", name(s)),
            GroupChange::TerminateGroup => "ended the group".to_string(),
            GroupChange::AttributeAccess(_) | GroupChange::MemberAccess(_) | GroupChange::MemberLabelAccess(_) => "changed who may change the group".to_string(),
            _ => continue,
        };
        if !parts.contains(&t) {
            parts.push(t);
        }
    }
    (!parts.is_empty()).then(|| (editor.service_id_string(), parts.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_asked_by_path() {
        let aci = Aci::from_uuid_bytes([1; 16]);
        assert_eq!(credential_path(aci, "abcd", &[0x0f, 0xa0]), "/v1/profile/01010101-0101-0101-0101-010101010101/abcd/0fa0?credentialType=expiringProfileKey");
    }

    #[test]
    fn a_group_photo_is_a_small_jpeg() {
        let path = std::env::temp_dir().join(format!("mz-signal-photo-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(2000, 1000, image::Rgba([200, 10, 10, 128])).save(&path).unwrap();
        let jpeg = photo(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (640, 320));
        assert!(photo(std::path::Path::new("no such picture.png")).unwrap_err().contains("no such picture.png"));
    }

    #[test]
    fn a_link_is_read() {
        let link = GroupInviteLink { master_key: [7; 32], password: vec![1, 2, 3] };
        assert_eq!(GroupInviteLink::parse(&link.to_url()), Some(link));
        assert_eq!(GroupInviteLink::parse("https://example.org/#abc"), None);
    }
}
