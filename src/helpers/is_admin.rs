use teloxide::{prelude::*, types::Message};

pub async fn is_admin(bot: &Bot, msg: &Message) -> ResponseResult<bool> {
    let Some(user) = msg.from.as_ref() else {
        return Ok(false);
    };

    let member = bot.get_chat_member(msg.chat.id, user.id).await?;

    Ok(member.is_privileged())
}
