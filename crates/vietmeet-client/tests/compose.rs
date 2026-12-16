//! Run with the API and PostgreSQL from infra/docker-compose.yml.
use std::{collections::HashSet, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Barrier, oneshot},
    task::JoinSet,
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message as Frame,
        client::IntoClientRequest,
        handshake::server::{Request, Response},
        http::HeaderValue,
    },
};
use vietmeet_client::{
    ClientEvent, HttpMeetingClient, JoinRequest, Joined, MeetingClient, Message, ServerEvent,
};

/// API root; `scripts/dev.sh test` sets it from `API_PORT`.
fn api() -> String {
    std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into())
}
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn join(client: &HttpMeetingClient, code: &str) -> Joined {
    client
        .join(
            code,
            JoinRequest {
                display_name: " Hà ".into(),
            },
        )
        .await
        .expect("join")
}

async fn ws(code: &str, token: &str, after: u64) -> Socket {
    let root = api().replacen("http", "ws", 1);
    let url = format!("{root}/api/v1/meetings/{code}/ws?after={after}");
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    tokio_tungstenite::connect_async(request)
        .await
        .expect("WebSocket upgrade")
        .0
}

fn command(id: &str) -> ClientEvent {
    ClientEvent::Send {
        client_id: id.into(),
        text: "Tiếng Việt".into(),
    }
}

async fn send(socket: &mut Socket, id: &str) {
    let body = serde_json::to_string(&command(id)).unwrap();
    socket.send(Frame::Text(body.into())).await.unwrap();
}

fn message(event: ServerEvent) -> Message {
    match event {
        ServerEvent::Message { message } => message,
        ServerEvent::Error { code } => panic!("unexpected server error {code}"),
    }
}

async fn read(socket: &mut Socket) -> Message {
    loop {
        if let Frame::Text(text) = socket.next().await.expect("message frame").unwrap() {
            return message(serde_json::from_str(&text).unwrap());
        }
    }
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn concurrent_writers_and_replay() {
    timeout(Duration::from_secs(30), async {
        let client = HttpMeetingClient::new(&api()).unwrap();
        let room = client.create().await.unwrap().code;
        assert_eq!(client.get(&room).await.unwrap().code, room);
        for code in ["", ".", ".."] {
            assert_eq!(client.get(code).await.unwrap_err().code, "room_not_found");
        }
        assert_eq!(client.get("missing-room").await.unwrap_err().code, "room_not_found");
        let observer = join(&client, &room).await;
        let writer = join(&client, &room).await;
        assert_ne!(observer.participant_id, writer.participant_id);
        let other_room = client.create().await.unwrap().code;
        assert_eq!(client.history(&other_room, &observer.chat_token, 0).await.unwrap_err().code, "invalid_token");
        assert!(matches!(client.chat(&other_room, &observer.chat_token, 0).await, Err(err) if err.code == "invalid_token"));

        let mut original = ws(&room, &observer.chat_token, 0).await;
        let mut seed = ws(&room, &writer.chat_token, 0).await;
        send(&mut seed, "seed").await;
        assert_eq!(read(&mut original).await.seq, 1);
        original.close(None).await.unwrap();

        let mut writers = JoinSet::new();
        let gate = Arc::new(Barrier::new(5));
        for _ in 0..4 {
            let participant = join(&client, &room).await;
            let (room, gate) = (room.clone(), gate.clone());
            writers.spawn(async move {
                let mut socket = ws(&room, &participant.chat_token, 0).await;
                gate.wait().await;
                // Reuse the same ids across participants and repeat a send on each socket.
                for index in 0..32 {
                    send(&mut socket, &index.to_string()).await;
                }
                send(&mut socket, "0").await;
                loop {
                    let message = read(&mut socket).await;
                    if message.participant_id == participant.participant_id && message.client_id == "31" {
                        break;
                    }
                }
            });
        }
        gate.wait().await;
        let mut reconnected = ws(&room, &observer.chat_token, 1).await;
        let mut observed = Vec::new();
        for seq in 2..=129 {
            let message = read(&mut reconnected).await;
            assert_eq!(message.seq, seq);
            assert_eq!(message.display_name, "Hà");
            assert_eq!(message.text, "Tiếng Việt");
            observed.push((message.participant_id, message.client_id));
        }
        assert_eq!(observed.iter().collect::<HashSet<_>>().len(), 128);
        while let Some(writer) = writers.join_next().await {
            writer.unwrap();
        }

        // Confirm that an acknowledged retry echoes its original sequence only to its sender.
        let mut retry = ws(&room, &writer.chat_token, 129).await;
        send(&mut retry, "seed").await;
        assert_eq!(read(&mut retry).await.seq, 1);
        send(&mut retry, "tail").await;
        assert_eq!(read(&mut reconnected).await.seq, 130);

        let first = client.history(&room, &observer.chat_token, 0).await.unwrap();
        assert_eq!(first.len(), 100);
        let second = client.history(&room, &observer.chat_token, first[99].seq).await.unwrap();
        assert_eq!(second.len(), 30);
        let stored = first.into_iter().chain(second).collect::<Vec<_>>();
        assert!(stored.iter().map(|m| m.seq).eq(1..=130));
        assert!(stored[1..129].iter().map(|m| (&m.participant_id, &m.client_id))
            .eq(observed.iter().map(|(participant, id)| (participant, id))));
        assert!(client.history(&room, &observer.chat_token, 130).await.unwrap().is_empty());
    }).await.expect("concurrent replay timed out");
}

async fn proxy_upgrade(
    listener: &TcpListener,
    participant: &Joined,
    after: u64,
) -> WebSocketStream<TcpStream> {
    let (connection, _) = listener.accept().await.unwrap();
    let headers = |request: &Request, mut response: Response| {
        assert_eq!(
            request.uri().query(),
            Some(format!("after={after}").as_str())
        );
        let expected = format!("Bearer {}", participant.chat_token);
        assert!(request.headers()["authorization"] == expected.as_str());
        response.headers_mut().insert(
            "x-vietmeet-participant-id",
            HeaderValue::from_str(&participant.participant_id).unwrap(),
        );
        Ok(response)
    };
    accept_hdr_async(connection, headers).await.unwrap()
}

async fn read_command(proxy: &mut WebSocketStream<TcpStream>) -> Frame {
    loop {
        let frame = proxy.next().await.unwrap().unwrap();
        if let Frame::Text(text) = &frame {
            let ClientEvent::Send { client_id, .. } = serde_json::from_str(text).unwrap();
            assert_eq!(client_id, "pending");
            return frame;
        }
    }
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn transport_recovers_after_commit_without_echo() {
    timeout(Duration::from_secs(15), async {
        let client = HttpMeetingClient::new(&api()).unwrap();
        let room = client.create().await.unwrap().code;
        let participant = join(&client, &room).await;
        let peer = join(&client, &room).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local =
            HttpMeetingClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (committed, wait_for_commit) = oneshot::channel();
        let (reconnect, wait_for_peer) = oneshot::channel();
        let proxy_room = room.clone();
        let token = participant.chat_token.clone();
        let proxy = tokio::spawn(async move {
            let mut downstream = proxy_upgrade(&listener, &participant, 0).await;
            let mut upstream = ws(&proxy_room, &participant.chat_token, 0).await;
            upstream
                .send(read_command(&mut downstream).await)
                .await
                .unwrap();
            assert_eq!(read(&mut upstream).await.seq, 1);
            drop(downstream);
            drop(upstream);
            committed.send(()).unwrap();

            wait_for_peer.await.unwrap();
            let mut downstream = proxy_upgrade(&listener, &participant, 0).await;
            let mut upstream = ws(&proxy_room, &participant.chat_token, 0).await;
            upstream
                .send(read_command(&mut downstream).await)
                .await
                .unwrap();
            // A replay of both rows followed by the original echo of the retry.
            for seq in [1, 2, 1] {
                let message = read(&mut upstream).await;
                assert_eq!(message.seq, seq);
                let json = serde_json::to_string(&ServerEvent::Message { message }).unwrap();
                downstream.send(Frame::Text(json.into())).await.unwrap();
            }
            while let Some(Ok(frame)) = downstream.next().await {
                if matches!(frame, Frame::Close(_)) {
                    break;
                }
            }
        });

        let mut chat = local.chat(&room, &token, 0).await.unwrap();
        chat.outgoing.send(command("pending")).await.unwrap();
        wait_for_commit.await.unwrap();
        let mut peer = client.chat(&room, &peer.chat_token, 1).await.unwrap();
        peer.outgoing.send(command("pending")).await.unwrap();
        assert_eq!(message(peer.incoming.recv().await.unwrap()).seq, 2);
        reconnect.send(()).unwrap();
        let first = message(chat.incoming.recv().await.unwrap());
        let second = message(chat.incoming.recv().await.unwrap());
        assert_eq!((first.seq, second.seq), (1, 2));
        assert_ne!(first.participant_id, second.participant_id);
        assert!(
            timeout(Duration::from_millis(300), chat.incoming.recv())
                .await
                .is_err()
        );
        assert_eq!(client.history(&room, &token, 0).await.unwrap().len(), 2);
        drop(chat);
        proxy.await.unwrap();
    })
    .await
    .expect("transport recovery timed out");
}
