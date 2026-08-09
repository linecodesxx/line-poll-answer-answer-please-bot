use teloxide::{
    prelude::*,
    types::{MaybeAnonymousUser, PollAnswer},
};

use crate::SharedState;
use crate::helpers::state::save_state;

pub async fn handle_poll_answer(answer: PollAnswer, state: SharedState) -> ResponseResult<()> {
    let user = match &answer.voter {
        MaybeAnonymousUser::User(user) => user,
        MaybeAnonymousUser::Chat(_) => return Ok(()),
    };

    let poll_id = answer.poll_id.0.clone();
    let mut app_state = state.lock().await;

    let Some(poll) = app_state.polls.get_mut(&poll_id) else {
        return Ok(());
    };

    if answer.option_ids.is_empty() {
        poll.voters.remove(&user.id.0);
    } else {
        poll.voters.insert(user.id.0);
    }

    if let Err(error) = save_state(&app_state).await {
        log::error!("Не удалось сохранить голос: {error}");
    }

    Ok(())
}
