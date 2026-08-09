use crate::{ChatUser, MTProtoContext};
use anyhow::{Context, Result};
use std::collections::HashSet;

pub async fn get_group_members(mtctx: &MTProtoContext) -> Result<Vec<ChatUser>> {
    let peer = {
        let group = mtctx.group.read().await;
        *group
    }
    .context(
        "Группа ещё не привязана. Отправь в группе команду \
     /bind@PollAnswerPleaseBot",
    )?;

    let mut iterator = mtctx.client.iter_participants(peer);
    let mut members = Vec::<ChatUser>::new();
    let mut seen = HashSet::<u64>::new();

    while let Some(participant) = iterator.next().await? {
        let user = participant.user;

        if user.is_bot() || user.deleted() {
            continue;
        }

        let Some(raw_id) = user.id().bot_api_dialog_id() else {
            continue;
        };

        if raw_id <= 0 {
            continue;
        }

        let id = raw_id as u64;

        if !seen.insert(id) {
            continue;
        }

        let mut name = user.full_name();

        if name.trim().is_empty() {
            name = user
                .username()
                .map(|username| format!("@{username}"))
                .unwrap_or_else(|| format!("Пользователь {id}"));
        }
        members.push(ChatUser { id, name });
    }
    members.sort_by_key(|member| member.name.to_lowercase());
    Ok(members)
}
