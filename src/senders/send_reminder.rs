use crate::helpers::escape_html::escape_html;
use crate::helpers::get_group_members::get_group_members;
use crate::helpers::get_last_poll::get_last_poll;
use crate::{ChatUser, Config, MTProtoContext, SharedState, TrackedPoll};
use anyhow::Result;
use teloxide::Bot;
use teloxide::payloads::SendMessageSetters;
use teloxide::prelude::*;
use teloxide::types::{MessageId, ParseMode, ReplyParameters};

pub async fn send_reminder(
    bot: &Bot,
    state: &SharedState,
    config: &Config,
    mtctx: &MTProtoContext,
) -> Result<()> {
    let poll = get_last_poll(state).await?;
    send_poll_reminder(bot, &poll, config, mtctx, true).await
}

pub async fn send_poll_reminder(
    bot: &Bot,
    poll: &TrackedPoll,
    config: &Config,
    mtctx: &MTProtoContext,
    announce_complete: bool,
) -> Result<()> {
    let members = get_group_members(mtctx).await?;

    if members.is_empty() {
        bot.send_message(
            ChatId(config.group_chat_id),
            "⚠️ Не удалось найти участников группы.",
        )
        .await?;

        return Ok(());
    }

    let (voted, not_voted): (Vec<&ChatUser>, Vec<&ChatUser>) = members
        .iter()
        .partition(|member| poll.voters.contains(&member.id));

    if not_voted.is_empty() {
        if announce_complete {
            bot.send_message(
                ChatId(config.group_chat_id),
                "✅ Все участники проголосовали!",
            )
            .reply_parameters(ReplyParameters::new(MessageId(poll.message_id)))
            .await?;
        }

        return Ok(());
    }

    let header = format!(
        "📢 <b>Пожалуйста, проголосуйте!</b>\n\n\
         Опрос: <b>{}</b>\n\
         Проголосовали: <b>{}/{}</b>\n\n",
        escape_html(&poll.question),
        voted.len(),
        members.len(),
    );

    let mut chunks = Vec::<String>::new();
    let mut current = header;

    for member in not_voted {
        let mention = format!(
            "• <a href=\"tg://user?id={}\">{}</a> — <code>{}</code>\n",
            member.id,
            escape_html(&member.name),
            member.id,
        );

        if current.len() + mention.len() > 3000 {
            chunks.push(current);
            current = String::new();
        }
        current.push_str(&mention);
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    for chunk in chunks {
        bot.send_message(ChatId(config.group_chat_id), chunk)
            .parse_mode(ParseMode::Html)
            .reply_parameters(ReplyParameters::new(MessageId(poll.message_id)))
            .await?;
    }

    Ok(())
}
