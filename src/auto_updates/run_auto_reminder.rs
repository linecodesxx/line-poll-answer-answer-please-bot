use crate::helpers::state::save_state;
use crate::senders::send_reminder::send_poll_reminder;
use crate::{Config, MTProtoContext, SharedState, TrackedPoll};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use teloxide::Bot;

const UNTIMED_REMINDER_INTERVAL_SECONDS: i64 = 8 * 60 * 60;
const HALF_HOUR_SECONDS: i64 = 30 * 60;
const SAMARA_UTC_OFFSET_SECONDS: i64 = 4 * 60 * 60;
const QUIET_HOURS_START: i64 = 22 * 60 * 60;
const QUIET_HOURS_END: i64 = 8 * 60 * 60;

#[derive(Default)]
struct DueReminders {
    halfway: bool,
    ending: bool,
    untimed: bool,
    adjusted_untimed_at: Option<i64>,
}

impl DueReminders {
    fn should_send(&self) -> bool {
        self.halfway || self.ending || self.untimed
    }
}

pub async fn run_auto_reminder(
    bot: Bot,
    state: SharedState,
    config: Arc<Config>,
    mt: MTProtoContext,
) {
    if config.auto_remind_minutes == 0 {
        return;
    }

    let check_period = Duration::from_secs(config.auto_remind_minutes.saturating_mul(60));
    let mut interval = tokio::time::interval(check_period);

    // Первый tick срабатывает сразу — пропускаем его.
    interval.tick().await;

    loop {
        interval.tick().await;
        let now = unix_timestamp();

        let polls = {
            let mut app_state = state.lock().await;
            if app_state.forget_expired(now)
                && let Err(error) = save_state(&app_state).await
            {
                log::error!("Не удалось сохранить очистку завершённых опросов: {error}");
            }

            app_state
                .polls
                .iter()
                .map(|(poll_id, poll)| (poll_id.clone(), poll.clone()))
                .collect::<Vec<_>>()
        };

        for (poll_id, poll) in polls {
            let now = unix_timestamp();
            let due = reminders_due(&poll, now);

            if let Some(adjusted_at) = due.adjusted_untimed_at {
                let mut app_state = state.lock().await;
                if let Some(stored_poll) = app_state.polls.get_mut(&poll_id) {
                    stored_poll.next_reminder_at = Some(adjusted_at);
                    if let Err(error) = save_state(&app_state).await {
                        log::error!("Не удалось сохранить расписание напоминания: {error}");
                    }
                }
            }

            if !due.should_send() {
                continue;
            }

            match send_poll_reminder(&bot, &poll, &config, &mt, false).await {
                Ok(()) => {
                    let mut app_state = state.lock().await;
                    let Some(stored_poll) = app_state.polls.get_mut(&poll_id) else {
                        continue;
                    };

                    if due.halfway {
                        stored_poll.halfway_reminded = true;
                    }
                    if due.ending {
                        stored_poll.ending_reminded = true;
                    }
                    if due.untimed {
                        stored_poll.next_reminder_at = Some(next_allowed_untimed_reminder(
                            now + UNTIMED_REMINDER_INTERVAL_SECONDS,
                        ));
                    }

                    if let Err(error) = save_state(&app_state).await {
                        log::error!("Не удалось сохранить отправленное напоминание: {error}");
                    }
                }
                Err(error) => {
                    log::error!("Ошибка автоматического напоминания: {error}");
                }
            }
        }
    }
}

fn reminders_due(poll: &TrackedPoll, now: i64) -> DueReminders {
    if let Some(closes_at) = poll.closes_at {
        if now >= closes_at {
            return DueReminders::default();
        }

        let Some(created_at) = poll.created_at else {
            return DueReminders {
                ending: !poll.ending_reminded && now >= closes_at - HALF_HOUR_SECONDS,
                ..DueReminders::default()
            };
        };

        let halfway_at = created_at + (closes_at - created_at) / 2;
        let ending_at = closes_at - HALF_HOUR_SECONDS;

        return DueReminders {
            halfway: !poll.halfway_reminded && now >= halfway_at,
            // Для короткого опроса точка «за 30 минут» была бы раньше
            // его создания, поэтому такое напоминание пропускаем.
            ending: !poll.ending_reminded && ending_at > created_at && now >= ending_at,
            ..DueReminders::default()
        };
    }

    let scheduled_at = poll
        .next_reminder_at
        .unwrap_or_else(|| poll.created_at.unwrap_or(now) + UNTIMED_REMINDER_INTERVAL_SECONDS);
    let allowed_at = next_allowed_untimed_reminder(scheduled_at);

    DueReminders {
        untimed: now >= allowed_at,
        adjusted_untimed_at: (poll.next_reminder_at != Some(allowed_at)).then_some(allowed_at),
        ..DueReminders::default()
    }
}

fn next_allowed_untimed_reminder(timestamp: i64) -> i64 {
    let local_timestamp = timestamp + SAMARA_UTC_OFFSET_SECONDS;
    let seconds_since_midnight = local_timestamp.rem_euclid(24 * 60 * 60);

    if seconds_since_midnight < QUIET_HOURS_END {
        timestamp + (QUIET_HOURS_END - seconds_since_midnight)
    } else if seconds_since_midnight >= QUIET_HOURS_START {
        timestamp + (24 * 60 * 60 - seconds_since_midnight) + QUIET_HOURS_END
    } else {
        timestamp
    }
}

fn unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn poll(created_at: i64, closes_at: Option<i64>) -> TrackedPoll {
        TrackedPoll {
            question: "Test".to_string(),
            message_id: 1,
            voters: HashSet::new(),
            created_at: Some(created_at),
            closes_at,
            halfway_reminded: false,
            ending_reminded: false,
            next_reminder_at: closes_at
                .is_none()
                .then_some(created_at + UNTIMED_REMINDER_INTERVAL_SECONDS),
        }
    }

    #[test]
    fn timed_poll_reminds_at_halfway_and_half_hour_before_end() {
        let tracked = poll(0, Some(4 * 60 * 60));

        assert!(!reminders_due(&tracked, 2 * 60 * 60 - 1).should_send());
        assert!(reminders_due(&tracked, 2 * 60 * 60).halfway);
        assert!(reminders_due(&tracked, 3 * 60 * 60 + 30 * 60).ending);
    }

    #[test]
    fn short_timed_poll_skips_half_hour_reminder() {
        let tracked = poll(0, Some(10 * 60));

        assert!(reminders_due(&tracked, 5 * 60).halfway);
        assert!(!reminders_due(&tracked, 9 * 60).ending);
    }

    #[test]
    fn untimed_night_reminder_is_postponed_until_eight_in_samara() {
        // 2026-08-10 23:00 SAMT expressed relative to the local day start.
        let local_day_start_utc = -SAMARA_UTC_OFFSET_SECONDS;
        let at_23 = local_day_start_utc + 23 * 60 * 60;

        assert_eq!(
            next_allowed_untimed_reminder(at_23),
            local_day_start_utc + 24 * 60 * 60 + 8 * 60 * 60
        );
    }

    #[test]
    fn daytime_untimed_reminder_is_not_shifted() {
        let at_noon_samara = -SAMARA_UTC_OFFSET_SECONDS + 12 * 60 * 60;
        assert_eq!(
            next_allowed_untimed_reminder(at_noon_samara),
            at_noon_samara
        );
    }
}
