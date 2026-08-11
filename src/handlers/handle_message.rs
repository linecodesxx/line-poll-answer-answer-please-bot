use std::{collections::HashSet, sync::Arc};

use teloxide::types::ReplyParameters;
use teloxide::{
    prelude::*,
    types::{ChatId, InputPollOption, Message, PollType},
};

use crate::helpers::command_name::command_name;
use crate::helpers::is_admin::is_admin;
use crate::helpers::state::save_state;
use crate::senders::send_reminder::send_reminder;
use crate::senders::send_status::send_poll_status;
use crate::{Config, MTProtoContext, SharedState, TrackedPoll};

pub async fn handle_message(
    bot: Bot,
    message: Message,
    state: SharedState,
    config: Arc<Config>,
    mtctx: MTProtoContext,
) -> ResponseResult<()> {
    if message.chat.id.0 != config.group_chat_id {
        return Ok(());
    }

    if let Some(text) = message.text() {
        let command = command_name(text).filter(|command| command.starts_with('/'));

        if command.is_some() && !is_admin(&bot, &message).await? {
            // MTProto-обработчик удалит сообщение. Здесь важно не успеть
            // выполнить команду до удаления.
            return Ok(());
        }

        match command {
            Some("/help") | Some("/start") => {
                bot.send_message(
                    message.chat.id,
                    "Команды:\n\
                     /bind — привязать приватную группу\n\
                     /status — статистика опроса (ответом на него)\n\
                     /remind — отметить тех, кто не проголосовал\n\
                     /stop — завершить опрос без таймера (ответом на него)\n\
                     /chatid — показать ID группы\n\n\
                     Опрос должен быть обычным и неанонимным.",
                )
                .await?;

                return Ok(());
            }
            Some("/bind") => {
                let is_bound = mtctx.group.read().await.is_some();
                let text = if is_bound {
                    "✅ Группа привязана. Бот может получать список участников."
                } else {
                    "⚠️ Команда получена, но MTProto ещё не получил данные группы. Попробуй ещё раз через несколько секунд."
                };

                bot.send_message(message.chat.id, text).await?;
                return Ok(());
            }
            Some("/status") => {
                let Some(reply) = message.reply_to_message() else {
                    bot.send_message(message.chat.id, "Ответь командой /status на нужный опрос.")
                        .await?;
                    return Ok(());
                };
                let Some(replied_poll) = reply.poll() else {
                    bot.send_message(
                        message.chat.id,
                        "Команда /status должна быть ответом на опрос.",
                    )
                    .await?;
                    return Ok(());
                };

                let poll = {
                    let app_state = state.lock().await;
                    app_state.polls.get(&replied_poll.id.0).cloned()
                };
                let Some(poll) = poll else {
                    bot.send_message(
                        message.chat.id,
                        "Этот опрос уже завершён или не отслеживается.",
                    )
                    .await?;
                    return Ok(());
                };

                if let Err(error) =
                    send_poll_status(&bot, &poll, &config, &mtctx, Some(reply.id)).await
                {
                    bot.send_message(
                        message.chat.id,
                        format!("❌ Не удалось показать статус:\n{error}"),
                    )
                    .await?;
                }
                return Ok(());
            }
            Some("/stop") => {
                let Some(reply) = message.reply_to_message() else {
                    bot.send_message(message.chat.id, "Ответь командой /stop на нужный опрос.")
                        .await?;
                    return Ok(());
                };
                let Some(replied_poll) = reply.poll() else {
                    bot.send_message(
                        message.chat.id,
                        "Команда /stop должна быть ответом на опрос.",
                    )
                    .await?;
                    return Ok(());
                };

                let tracked = {
                    let app_state = state.lock().await;
                    app_state.polls.get(&replied_poll.id.0).cloned()
                };
                let Some(tracked) = tracked else {
                    bot.send_message(
                        message.chat.id,
                        "Этот опрос уже завершён или не отслеживается.",
                    )
                    .await?;
                    return Ok(());
                };

                if tracked.closes_at.is_some() {
                    bot.send_message(
                        message.chat.id,
                        "У этого опроса есть таймер. После его окончания бот автоматически забудет опрос.",
                    )
                    .await?;
                    return Ok(());
                }

                bot.stop_poll(message.chat.id, reply.id).await?;

                {
                    let mut app_state = state.lock().await;
                    app_state.remove_poll(&replied_poll.id.0);
                    if let Err(error) = save_state(&app_state).await {
                        log::error!("Не удалось сохранить остановку опроса: {error}");
                    }
                }

                bot.send_message(message.chat.id, "⏹ Опрос завершён и удалён из напоминаний.")
                    .reply_parameters(ReplyParameters::new(reply.id))
                    .await?;
                return Ok(());
            }
            Some("/remind") => {
                if let Err(error) = send_reminder(&bot, &state, &config, &mtctx).await {
                    bot.send_message(
                        message.chat.id,
                        format!("❌ Не удалось отправить напоминание:\n{error}"),
                    )
                    .await?;
                }
                return Ok(());
            }
            Some("/chatid") => {
                bot.send_message(message.chat.id, format!("Chat ID: {}", message.chat.id.0))
                    .await?;
                return Ok(());
            }
            _ => {}
        }
    }

    let Some(poll) = message.poll() else {
        return Ok(());
    };

    if message
        .from
        .as_ref()
        .map(|user| user.is_bot)
        .unwrap_or(false)
    {
        return Ok(());
    }

    if poll.is_anonymous {
        bot.send_message(
            message.chat.id,
            "❌ Анонимный опрос нельзя использовать.\n\
               Создай такой же опрос с отключённой анонимностью.",
        )
        .await?;
        return Ok(());
    }

    let options: Vec<InputPollOption> = poll
        .options
        .iter()
        .map(|option| InputPollOption::new(option.text.clone()))
        .collect();

    let mut send_poll = bot
        .send_poll(ChatId(config.group_chat_id), poll.question.clone(), options)
        .is_anonymous(false)
        .allows_multiple_answers(poll.allows_multiple_answers)
        .type_(PollType::Regular);

    if let Some(open_period) = poll.open_period {
        send_poll = send_poll.open_period(open_period.seconds() as u16);
    } else if let Some(close_date) = poll.close_date {
        send_poll = send_poll.close_date(close_date);
    }

    let sent_message = send_poll.await?;

    let Some(created_poll) = sent_message.poll() else {
        bot.send_message(message.chat.id, "❌ Telegram не вернул созданный опрос.")
            .await?;
        return Ok(());
    };

    let created_poll_id = created_poll.id.0.clone();
    let created_at = sent_message.date.timestamp();
    let closes_at = created_poll
        .close_date
        .map(|date| date.timestamp())
        .or_else(|| {
            created_poll
                .open_period
                .map(|period| created_at + i64::from(period.seconds()))
        });

    {
        let mut app_state = state.lock().await;

        app_state.polls.insert(
            created_poll_id.clone(),
            TrackedPoll {
                question: poll.question.clone(),
                message_id: sent_message.id.0,
                voters: HashSet::new(),
                created_at: Some(created_at),
                closes_at,
                halfway_reminded: false,
                ending_reminded: false,
                next_reminder_at: closes_at.is_none().then_some(created_at + 8 * 60 * 60),
            },
        );
        app_state.last_poll_id = Some(created_poll_id);

        if let Err(error) = save_state(&app_state).await {
            log::error!("Не удалось сохранить state.json: {error}");
        }
    }

    if let Err(error) = bot.delete_message(message.chat.id, message.id).await {
        log::error!("Не удалось удалить исходный опрос: {error}");

        bot.send_message(
            message.chat.id,
            "⚠️ Новый опрос создан, но исходный удалить не удалось.\n\
             Проверь право бота «Удаление сообщений».",
        )
        .await?;
    }
    bot.send_message(
        message.chat.id,
        "✅ Опрос принят. Я буду учитывать уникальных проголосовавших.",
    )
    .reply_parameters(ReplyParameters::new(sent_message.id))
    .await?;
    Ok(())
}
