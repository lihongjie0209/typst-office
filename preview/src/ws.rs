//! A read-only wake-up channel. The HTTP revision endpoint owns the snapshot
//! and computes deltas from the revision actually displayed by each client.

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use tokio::{sync::watch, time};

use super::Live;

const HEARTBEAT: Duration = Duration::from_secs(15);

fn same_origin(headers: &HeaderMap) -> bool {
    // Host is separately constrained to the bound loopback socket by the router.
    let Some(host) = headers.get(header::HOST).and_then(|s| s.to_str().ok()) else {
        return false;
    };
    let mut origins = headers.get_all(header::ORIGIN).iter();
    origins.next().is_some_and(|s| s == format!("http://{host}").as_str())
        && origins.next().is_none()
}

pub(super) async fn events(
    State(live): State<Arc<Live>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let revisions = live.events.subscribe();
    upgrade
        .max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| stream(socket, revisions))
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        time::timeout(Duration::from_secs(5), socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn stream(mut socket: WebSocket, mut revisions: watch::Receiver<Value>) {
    let mut interval = time::interval_at(time::Instant::now() + HEARTBEAT, HEARTBEAT);
    interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let mut awaiting_pong = false;
    loop {
        // A new subscriber gets the latest notification immediately. Slow
        // subscribers skip intermediate versions without buffering a backlog.
        let notification = revisions.borrow_and_update().to_string();
        if !send(&mut socket, Message::Text(notification.into())).await {
            return;
        }
        loop {
            tokio::select! {
                changed = revisions.changed() => {
                    if changed.is_err() { return; }
                    break;
                }
                _ = interval.tick() => {
                    // Web browsers automatically answer pings, but JavaScript
                    // cannot observe them. Send a visible heartbeat as well.
                    if awaiting_pong
                        || !send(&mut socket, Message::Ping(Default::default())).await
                        || !send(&mut socket, Message::Text(r#"{"heartbeat":true}"#.into())).await
                    {
                        return;
                    }
                    awaiting_pong = true;
                }
                inbound = socket.recv() => match inbound {
                    Some(Ok(Message::Pong(_))) => awaiting_pong = false,
                    Some(Ok(Message::Ping(_))) => {}
                    _ => return,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_served_origin_may_subscribe() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "127.0.0.1:4717".parse().unwrap());
        assert!(!same_origin(&headers));
        for invalid in ["null", "http://127.0.0.1:4718", "http://127.0.0.1:4717.evil"] {
            headers.insert(header::ORIGIN, invalid.parse().unwrap());
            assert!(!same_origin(&headers));
        }
        headers.insert(header::ORIGIN, "http://127.0.0.1:4717".parse().unwrap());
        assert!(same_origin(&headers));
        headers.append(header::ORIGIN, "null".parse().unwrap());
        assert!(!same_origin(&headers));
    }
}
