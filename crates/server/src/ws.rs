//! Real-time sync. The client opens /api/ws and sends its token as the first message;
//! after that it receives every change made in any team it belongs to, as JSON events.
//!
//! Every 25 s the server re-checks the session (so logout / password reset / user removal
//! cut the stream) and sends a `{"type":"ping"}` text frame, which the browser can see:
//! the client reconnects and resyncs if it hears nothing for a while.
use crate::{api, db, AppState};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use apiferry_core::Event;
use futures_util::{SinkExt, StreamExt};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

const SEND_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn handler(ws: WebSocketUpgrade, State(st): State<Arc<AppState>>) -> Response {
    // Clients only send the token and pongs: keep frames small.
    ws.max_message_size(16 * 1024).on_upgrade(move |socket| run(socket, st))
}

fn teams(st: &AppState, user_id: &str) -> HashSet<String> {
    let c = st.conn();
    db::teams_of(&c, user_id).map(|t| t.into_iter().map(|t| t.id).collect()).unwrap_or_default()
}

async fn run(socket: WebSocket, st: Arc<AppState>) {
    let (mut tx, mut rx) = socket.split();

    // 1. authenticate with the first message
    let token = match tokio::time::timeout(Duration::from_secs(10), rx.next()).await {
        Ok(Some(Ok(Message::Text(t)))) => t.trim().to_string(),
        _ => return,
    };
    let Some(user) = api::user_for_token(&st, &token) else {
        let _ = tx.send(Message::Text(r#"{"type":"auth_failed"}"#.into())).await;
        return;
    };
    // subscribe first, then read memberships, so no change slips between the two
    let mut events = st.events.subscribe();
    let mut my_teams = teams(&st, &user.id);
    if tx.send(Message::Text(r#"{"type":"ready"}"#.into())).await.is_err() {
        return;
    }

    let mut tick = tokio::time::interval(Duration::from_secs(25));
    tick.tick().await;
    loop {
        tokio::select! {
            ev = events.recv() => {
                let msg = match ev {
                    Ok(m) => m,
                    // fell behind: memberships may have changed too; client refetches everything
                    Err(RecvError::Lagged(_)) => {
                        my_teams = teams(&st, &user.id);
                        if send(&mut tx, r#"{"type":"resync"}"#.into()).await.is_err() { break; }
                        continue;
                    }
                    Err(RecvError::Closed) => break,
                };
                let relevant = match &msg.event {
                    Event::TeamsChanged { user_ids } => {
                        if user_ids.contains(&user.id) {
                            my_teams = teams(&st, &user.id);
                            true
                        } else { false }
                    }
                    other => other.team_id().is_some_and(|t| my_teams.contains(t)),
                };
                if relevant && send(&mut tx, msg.json.clone()).await.is_err() { break; }
            }
            msg = rx.next() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
            _ = tick.tick() => {
                if api::user_for_token(&st, &token).is_none() {
                    let _ = send(&mut tx, r#"{"type":"auth_failed"}"#.into()).await;
                    break;
                }
                if send(&mut tx, r#"{"type":"ping"}"#.into()).await.is_err() { break; }
            }
        }
    }
}

/// A stuck client (half-open TCP) must not hold this task forever.
async fn send(tx: &mut futures_util::stream::SplitSink<WebSocket, Message>, text: String) -> Result<(), ()> {
    match tokio::time::timeout(SEND_TIMEOUT, tx.send(Message::Text(text.into()))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}
