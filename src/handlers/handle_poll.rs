use teloxide::{prelude::ResponseResult, types::Poll};

use crate::{SharedState, helpers::state::save_state};

pub async fn handle_poll(poll: Poll, state: SharedState) -> ResponseResult<()> {
    if !poll.is_closed {
        return Ok(());
    }

    let mut app_state = state.lock().await;
    if !app_state.remove_poll(&poll.id.0) {
        return Ok(());
    }

    if let Err(error) = save_state(&app_state).await {
        log::error!("Не удалось забыть завершённый опрос: {error}");
    }

    Ok(())
}
