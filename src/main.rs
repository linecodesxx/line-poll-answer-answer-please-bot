mod auto_updates;
mod handlers;
mod helpers;
mod senders;

use std::{
    collections::{HashMap, HashSet},
    env,
    sync::Arc,
};

use anyhow::{Context, Result, anyhow};

use grammers_client::{Client, client::UpdatesConfiguration};
use grammers_mtsender::SenderPool;
use grammers_session::{
    Session,
    storages::SqliteSession,
    types::{PeerAuth, PeerId, PeerKind, PeerRef},
};

use serde::{Deserialize, Serialize};

use teloxide::{dispatching::UpdateFilterExt, prelude::*, types::Update as TgUpdate};

use tokio::sync::{Mutex, RwLock};

use crate::{
    auto_updates::{mtproto_updates::run_mtproto_updates, run_auto_reminder::run_auto_reminder},
    handlers::{handle_message::handle_message, handle_poll_answer::handle_poll_answer},
    helpers::state::load_state,
};

const STATE_FILE: &str = "state.json";
const SESSION_FILE: &str = "telegram.session";

type SharedState = Arc<Mutex<AppState>>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct AppState {
    polls: HashMap<String, TrackedPoll>,
    last_poll_id: Option<String>,
}

impl AppState {
    fn remove_poll(&mut self, poll_id: &str) -> bool {
        let removed = self.polls.remove(poll_id).is_some();
        if self.last_poll_id.as_deref() == Some(poll_id) {
            self.last_poll_id = self.polls.keys().next().cloned();
        }
        removed
    }

    fn forget_expired(&mut self, now: i64) -> bool {
        let expired_ids: Vec<_> = self
            .polls
            .iter()
            .filter(|(_, poll)| poll.closes_at.is_some_and(|closes_at| closes_at <= now))
            .map(|(poll_id, _)| poll_id.clone())
            .collect();

        for poll_id in &expired_ids {
            self.remove_poll(poll_id);
        }
        !expired_ids.is_empty()
    }
}

#[derive(Clone)]
struct Config {
    group_chat_id: i64,
    auto_remind_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrackedPoll {
    question: String,
    message_id: i32,
    voters: HashSet<u64>,
    #[serde(default)]
    created_at: Option<i64>,
    #[serde(default)]
    closes_at: Option<i64>,
    #[serde(default)]
    halfway_reminded: bool,
    #[serde(default)]
    ending_reminded: bool,
    #[serde(default)]
    next_reminder_at: Option<i64>,
}

#[derive(Clone)]
struct MTProtoContext {
    pub client: Client,
    pub group: Arc<RwLock<Option<PeerRef>>>,
}

#[derive(Debug)]
struct ChatUser {
    id: u64,
    name: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    pretty_env_logger::init();

    let token = env::var("TELOXIDE_TOKEN").context("Нет TELOXIDE_TOKEN в .env")?;

    let api_id: i32 = env::var("API_ID")
        .context("Нет API_ID в .env")?
        .parse()
        .context("API_ID должен быть числом")?;

    let api_hash = env::var("API_HASH").context("Нет API_HASH в .env")?;

    let group_chat_id: i64 = env::var("GROUP_CHAT_ID")
        .context("В .env не указан GROUP_CHAT_ID")?
        .parse()
        .context("GROUP_CHAT_ID должен быть числом")?;

    let auto_remind_minutes = env::var("AUTO_REMIND_MINUTES")
        .unwrap_or_else(|_| "1".to_string())
        .parse::<u64>()
        .context("AUTO_REMIND_MINUTES должен быть числом")?;

    /*
     * Обычный Telegram Bot API клиент.
     */
    let bot = Bot::new(token.clone());

    let config = Arc::new(Config {
        group_chat_id,
        auto_remind_minutes,
    });

    let state: SharedState = Arc::new(Mutex::new(load_state().await?));

    /*
     * MTProto-сессия.
     */
    let session = Arc::new(
        SqliteSession::open(SESSION_FILE)
            .await
            .map_err(|error| anyhow!("Не удалось открыть MTProto-сессию: {error}"))?,
    );

    let peer_id = PeerId::from_bot_api_dialog_id(group_chat_id)
        .ok_or_else(|| anyhow!("Некорректный GROUP_CHAT_ID"))?;

    let cached_group_peer = session
        .peer_ref(peer_id)
        .await
        .map_err(|error| anyhow!("Не удалось прочитать группу из MTProto-сессии: {error}"))?
        .or_else(|| {
            (peer_id.kind() == PeerKind::Chat).then_some(PeerRef {
                id: peer_id,
                auth: PeerAuth::default(),
            })
        });

    let group_peer = Arc::new(RwLock::new(cached_group_peer));

    let SenderPool {
        runner,
        handle,
        updates,
    } = SenderPool::new(Arc::clone(&session), api_id);

    /*
     * Запускаем сетевой MTProto runner.
     */
    tokio::spawn(runner.run());

    let client = Client::new(handle);

    if !client
        .is_authorized()
        .await
        .map_err(|error| anyhow!("Не удалось проверить MTProto-авторизацию: {error}"))?
    {
        println!("Авторизуем BotFather-бота через MTProto...");

        client
            .bot_sign_in(&token, &api_hash)
            .await
            .map_err(|error| anyhow!("Не удалось авторизовать бота через MTProto: {error}"))?;

        log::info!("Бот авторизован через MTProto");
    }

    let update_stream = match client
        .stream_updates(updates, UpdatesConfiguration::default())
        .await
    {
        Ok(stream) => stream,

        Err(error) => {
            return Err(anyhow!("Не удалось запустить MTProto updates: {error}"));
        }
    };

    let mtproto = MTProtoContext {
        client: client.clone(),
        group: group_peer,
    };

    /*
     * Слушаем MTProto-команду /bind.
     */
    tokio::spawn(run_mtproto_updates(
        update_stream,
        config.clone(),
        mtproto.clone(),
    ));

    /*
     * Автоматические напоминания.
     */
    if config.auto_remind_minutes > 0 {
        tokio::spawn(run_auto_reminder(
            bot.clone(),
            state.clone(),
            config.clone(),
            mtproto.clone(),
        ));
    }

    let handler = dptree::entry()
        .branch(TgUpdate::filter_message().endpoint(handle_message))
        .branch(TgUpdate::filter_poll().endpoint(handlers::handle_poll::handle_poll))
        .branch(TgUpdate::filter_poll_answer().endpoint(handle_poll_answer));

    log::info!("Бот запущен");
    log::info!("GROUP_CHAT_ID={}", config.group_chat_id);

    /*
     * Передаём зависимости именно в тех типах,
     * которые принимают обработчики.
     */
    Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![state, config, mtproto])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;

    Ok(())
}
