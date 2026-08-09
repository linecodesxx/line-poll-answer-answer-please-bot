use crate::helpers::command_name::command_name;
use crate::{Config, MTProtoContext};

use grammers_client::{client::UpdateStream, update::Update};

use std::sync::Arc;

pub async fn run_mtproto_updates(
    mut updates: UpdateStream,
    config: Arc<Config>,
    mtctx: MTProtoContext,
) {
    loop {
        match updates.next().await {
            Ok(Update::NewMessage(message)) => {
                let is_target_group =
                    message.peer_id().bot_api_dialog_id() == Some(config.group_chat_id);
                let Some(command) = command_name(message.text()) else {
                    continue;
                };

                if !is_target_group || !command.starts_with('/') {
                    continue;
                }

                let peer = match message.peer_ref().await {
                    Ok(Some(peer)) => peer,
                    Ok(None) => {
                        log::error!("MTProto не вернул PeerRef для группы");
                        continue;
                    }
                    Err(error) => {
                        log::error!("Не удалось получить PeerRef группы: {error}");
                        continue;
                    }
                };

                let sender = match message.sender_ref().await {
                    Ok(Some(sender)) => sender,
                    Ok(None) => {
                        log::warn!("Не удалось определить отправителя команды {command}");
                        continue;
                    }
                    Err(error) => {
                        log::error!("Не удалось получить отправителя команды {command}: {error}");
                        continue;
                    }
                };

                let is_admin = match mtctx.client.get_permissions(peer, sender).await {
                    Ok(permissions) => permissions.is_admin(),
                    Err(error) => {
                        log::error!("Не удалось проверить права автора команды {command}: {error}");
                        continue;
                    }
                };

                if !is_admin {
                    if let Err(error) = message.delete().await {
                        log::error!(
                            "Не удалось удалить команду {command} от не-администратора: {error}"
                        );
                    }
                    continue;
                }

                if command != "/bind" {
                    continue;
                }

                {
                    let mut stored_peer = mtctx.group.write().await;
                    *stored_peer = Some(peer);
                }
                log::info!("Приватная группа успешно привязана");

                if let Err(error) = message
                    .respond(
                        "✅ Группа привязана.\n\
                         Теперь бот может получать список участников.",
                    )
                    .await
                {
                    log::error!("Не удалось ответить на /bind: {error}");
                }
            }
            Ok(_) => {}
            Err(error) => {
                log::error!("Ошибка MTProto update: {error}");
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        }
    }
}
