use crate::{AppState, STATE_FILE};
use anyhow::{Context, Result};

pub async fn load_state() -> Result<AppState> {
    match tokio::fs::read_to_string(STATE_FILE).await {
        Ok(content) => {
            let mut state: AppState = serde_json::from_str(&content)
                .context("В state.json находятся некорректные данные")?;

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or_default();
            if state.forget_expired(now) {
                save_state(&state).await?;
            }

            Ok(state)
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppState::default()),

        Err(error) => Err(error).context("Не удалось прочитать state.json"),
    }
}

pub async fn save_state(state: &AppState) -> Result<()> {
    let json = serde_json::to_string_pretty(state).context("Не удалось сериализовать состояние")?;

    tokio::fs::write(STATE_FILE, json)
        .await
        .context("Не удалось записать state.json")?;

    Ok(())
}
