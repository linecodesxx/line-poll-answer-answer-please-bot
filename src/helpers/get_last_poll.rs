use crate::{SharedState, TrackedPoll};
use anyhow::{Context, Result};

pub async fn get_last_poll(state: &SharedState) -> Result<TrackedPoll> {
    let app_state = state.lock().await;

    let poll_id = app_state
        .last_poll_id
        .as_ref()
        .context("Бот ещё не создавал опросы")?;

    app_state
        .polls
        .get(poll_id)
        .cloned()
        .context("Последний опрос не найден в state.json")
}
