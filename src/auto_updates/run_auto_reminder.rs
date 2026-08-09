use crate::helpers::state::save_state;
use crate::senders::send_reminder::send_poll_reminder;
use crate::{Config, MTProtoContext, SharedState};
use std::sync::Arc;
use std::time::Duration;
use teloxide::Bot;

pub async fn run_auto_reminder(
    bot: Bot,
    state: SharedState,
    config: Arc<Config>,
    mt: MTProtoContext,
) {
    let seconds = config.auto_remind_minutes.saturating_mul(60);

    if seconds == 0 {
        return;
    }

    let mut interval = tokio::time::interval(Duration::from_secs(seconds));

    /*
     * Первый tick срабатывает сразу — пропускаем его.
     */
    interval.tick().await;

    loop {
        interval.tick().await;

        let polls = {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or_default();
            let mut app_state = state.lock().await;
            if app_state.forget_expired(now)
                && let Err(error) = save_state(&app_state).await
            {
                log::error!("Не удалось сохранить очистку завершённых опросов: {error}");
            }

            app_state.polls.values().cloned().collect::<Vec<_>>()
        };

        for poll in polls {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or_default();
            if poll.closes_at.is_some_and(|closes_at| closes_at <= now) {
                continue;
            }

            if let Err(error) = send_poll_reminder(&bot, &poll, &config, &mt, false).await {
                log::error!("Ошибка автоматического напоминания: {error}");
            }
        }
    }
}
