//! Managing a group (Signal's groups v2): its name, description, members, admins, the
//! disappearing-messages timer and the invite link, and the changes others make, as text.
//!
//! presage reads groups but doesn't change them, so this builds libsignal-service's
//! GroupsManager itself, with the account's own credentials. A change goes to the group
//! server, which checks that you may make it; the store then gets the group's new state, and
//! an empty message at the new revision tells the members' devices to fetch it (presage puts
//! the store's revision on a group message and never a signed change; Signal's apps fetch a
//! group whose revision went up).

use crate::signal::Mgr;
use presage::libsignal_service::configuration::{ServiceConfiguration, ServiceCredentials, SignalServers};
use presage::libsignal_service::content::ContentBody;
use presage::libsignal_service::groups_v2::{decrypt_group, AccessRequired, GroupChange, GroupInviteLink, GroupOperations, GroupsManager, InMemoryCredentialsCache, Role};
use presage::libsignal_service::prelude::{phonenumber, GroupMasterKey, GroupSecretParams, ProtobufMessage};
use presage::libsignal_service::protocol::{Aci, ServiceId, E164};
use presage::libsignal_service::push_service::PushService;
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

/// libsignal-service's GroupsManager, as presage builds it for itself.
async fn manager(m: &Mgr) -> R<GroupsManager<InMemoryCredentialsCache>> {
    let rd = m.registration_data();
    let phone = rd.phone_number.format().mode(phonenumber::Mode::E164).to_string();
    let credentials = ServiceCredentials {
        aci: Some(rd.service_ids.aci),
        pni: Some(rd.service_ids.pni),
        phonenumber: phone.parse::<E164>().map_err(|_| format!("Signal: not a phone number: {phone}"))?,
        password: Some(password(m)?),
        device_id: Some(m.device_id()),
    };
    let identified = PushService::new(SignalServers::Production, Some(credentials), "MultiZilla");
    let mut unidentified = PushService::new(SignalServers::Production, None, "MultiZilla");
    let ws = unidentified.ws::<Unidentified>("/v1/websocket/", "/v1/keepalive", &[], None).await.map_err(err)?;
    let params = ServiceConfiguration::from(SignalServers::Production).zkgroup_server_public_params;
    Ok(GroupsManager::new(rd.service_ids.clone(), identified, ws, InMemoryCredentialsCache::default(), params))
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
}

/// Makes a change to a group, saves its new state and tells the members. Gives the invite
/// link for `Change::NewLink`.
pub async fn change(m: &Mgr, key: [u8; 32], what: Change) -> R<Option<String>> {
    let me = Aci::from(m.registration_data().service_ids.aci);
    let mut group = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
    let ops = operations(&key);
    let mut rng = rand::rng();
    let mut a = Actions { version: group.revision + 1, ..Default::default() };
    let enc = |e: presage::libsignal_service::groups_v2::GroupDecodingError| err(format!("{e:?}"));
    let mut link = None;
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
                a.add_members_pending_profile_key.push(ops.build_add_pending_member_action(ServiceId::from(*who), me, Role::Default).map_err(enc)?);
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
    }
    let mut gm = manager(m).await?;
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
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let dm = DataMessage { timestamp: Some(ts), group_v2: Some(GroupContextV2 { master_key: Some(key.to_vec()), revision: None, group_change: None }), ..Default::default() };
    let mut mm = m.clone();
    if let Err(e) = mm.send_message_to_group(&key, ContentBody::DataMessage(dm), ts).await {
        log::warn!("signal: telling the group about the change: {e}");
    }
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
