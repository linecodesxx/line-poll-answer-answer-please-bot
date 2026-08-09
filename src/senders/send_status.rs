use crate::helpers::get_group_members::get_group_members;
use crate::{Config, MTProtoContext, TrackedPoll};
use teloxide::Bot;
use teloxide::payloads::SendMessageSetters;
use teloxide::types::{MessageId, ParseMode, ReplyParameters};

use anyhow::Result;

use crate::helpers::escape_html::escape_html;
use teloxide::prelude::*;

pub async fn send_poll_status(
    bot: &Bot,
    poll: &TrackedPoll,
    config: &Config,
    mtctx: &MTProtoContext,
    reply_to: Option<MessageId>,
) -> Result<()> {
    let members = get_group_members(mtctx).await?;

    let voted = members
        .iter()
        .filter(|member| poll.voters.contains(&member.id))
        .count();

    let header = format!(
        "📊 <b>{}</b>\n\n\
         Участников: <b>{}</b>\n\
         Проголосовали: <b>{}</b>\n\
         Не проголосовали: <b>{}</b>",
        escape_html(&poll.question),
        members.len(),
        voted,
        members.len().saturating_sub(voted),
    );

    let not_voted: Vec<_> = members
        .iter()
        .filter(|member| !poll.voters.contains(&member.id))
        .collect();

    let mut chunks = vec![header];
    if !not_voted.is_empty() {
        chunks[0].push_str("\n\n<b>Кто ещё не проголосовал:</b>\n");
        for member in not_voted {
            let mention = format!(
                "• <a href=\"tg://user?id={}\">{}</a>\n",
                member.id,
                escape_html(&member.name),
            );
            if chunks
                .last()
                .is_some_and(|chunk| chunk.len() + mention.len() > 3500)
            {
                chunks.push(String::new());
            }
            chunks
                .last_mut()
                .expect("chunks is never empty")
                .push_str(&mention);
        }
    }

    for chunk in chunks {
        let mut request = bot
            .send_message(ChatId(config.group_chat_id), chunk)
            .parse_mode(ParseMode::Html);
        if let Some(message_id) = reply_to {
            request = request.reply_parameters(ReplyParameters::new(message_id));
        }
        request.await?;
    }

    Ok(())
}
