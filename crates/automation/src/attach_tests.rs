// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn ready_handshake() -> impl Future<Output = io::Result<BufReader<Box<dyn Stream>>>> {
    let (stream, _) = tokio::io::duplex(64);
    std::future::ready(Ok(BufReader::new(Box::new(stream) as Box<dyn Stream>)))
}

#[tokio::test]
async fn queued_cancellation_and_eof_beat_a_ready_handshake() {
    let ping = r#"{"jsonrpc":"2.0","method":"ping","id":8}"#;
    let cancel = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#;
    for tail in [Some(cancel), None] {
        // All stdin bytes and the handshake are ready before the first poll.
        let bytes = format!("{ping}\n{}", tail.map_or(String::new(), |line| format!("{line}\n")));
        let mut input = BufReader::new(bytes.as_bytes()).lines();
        let mut output = Vec::new();
        let result = await_connection(ready_handshake(), std::future::pending(), &mut input, &mut output, &json!(7))
            .await
            .unwrap();
        assert!(matches!((tail, result), (Some(_), Opening::Cancelled) | (None, Opening::InputClosed)));
        assert_eq!(serde_json::from_slice::<Value>(&output).unwrap(), json!({"jsonrpc":"2.0","id":8,"result":{}}));
    }
}

#[tokio::test]
async fn an_expired_handshake_deadline_beats_queued_input() {
    let mut input = BufReader::new(&b"{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":8}\n"[..]).lines();
    let mut output = Vec::new();
    let result =
        await_connection(ready_handshake(), std::future::ready(()), &mut input, &mut output, &json!(7)).await.unwrap();
    assert!(matches!(result, Opening::Failed));
    assert!(output.is_empty());
}

/// Exercise the complete stdio bridge against a private endpoint and no desktop.
/// Each scenario has a wall-clock bound well below the 30-second reconnect wait.
async fn with_bridge<F>(name: &str, scenario: F)
where
    F: AsyncFnOnce(&str, &mut BridgeClient),
{
    let key = format!("control-{name}-{}", std::process::id());
    let (client, bridge) = tokio::io::duplex(65536);
    let (read, write) = tokio::io::split(bridge);
    let (read_client, write_client) = tokio::io::split(client);
    let mut client = BridgeClient { read: BufReader::new(read_client).lines(), write: write_client };
    let run = async {
        client
            .send(json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18",
            "clientInfo":{"name":"fixture","version":"1"},"capabilities":{}}}))
            .await;
        assert_eq!(client.reply().await["id"], 1);
        client.send(json!({"method":"notifications/initialized"})).await;
        scenario(&key, &mut client).await;
        drop(client);
    };
    tokio::time::timeout(Duration::from_secs(8), async {
        let (result, ()) = tokio::join!(run_bridge(&key, None, read, write), run);
        result.unwrap();
    })
    .await
    .unwrap();
}

struct BridgeClient {
    read: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    write: tokio::io::WriteHalf<tokio::io::DuplexStream>,
}

impl BridgeClient {
    async fn send(&mut self, mut v: Value) {
        v["jsonrpc"] = json!("2.0");
        self.write.write_all(format!("{v}\n").as_bytes()).await.unwrap();
    }

    async fn reply(&mut self) -> Value {
        serde_json::from_str(&self.read.next_line().await.unwrap().unwrap()).unwrap()
    }

    async fn call(&mut self, id: u32, command: &str) {
        self.send(json!({"id":id,"method":"tools/call","params":{"name":"command_run","arguments":{"id":command}}}))
            .await;
    }

    async fn ping(&mut self, id: u32) {
        self.send(json!({"id":id,"method":"ping"})).await;
        assert_eq!(self.reply().await, json!({"jsonrpc":"2.0","id":id,"result":{}}));
    }

    async fn cancel(&mut self, id: u32) {
        self.send(json!({"method":"notifications/cancelled","params":{"requestId":id}})).await;
    }

    async fn refused(&mut self, id: u32) {
        self.call(id, "project.save").await;
        let reply = self.reply().await;
        assert_eq!(reply["id"], id);
        assert_eq!(reply["error"]["code"], -32001);
    }
}

#[tokio::test]
async fn heartbeat_and_cancellation_during_reconnect_and_approval() {
    with_bridge("list", async |key, client| {
        client.call(2, "project.list").await;
        client.ping(3).await;
        client.refused(4).await;
        client.cancel(2).await;
        client.ping(5).await;

        let mut listener = Listener::bind(key, Endpoint::Mcp).unwrap();
        client.refused(6).await;
        client.call(7, "project.list").await;
        let mut desktop = BufReader::new(listener.accept().await.unwrap()).lines();
        assert!(desktop.next_line().await.unwrap().unwrap().contains("initialize"));
        desktop.get_mut().write_all(b"{\"id\":1,\"result\":{}}\n").await.unwrap();
        assert!(desktop.next_line().await.unwrap().unwrap().contains("notifications/initialized"));
        assert!(desktop.next_line().await.unwrap().unwrap().contains("project.list"));

        client.cancel(2).await; // Late cancellation of the earlier request must leave this session alone.
        client.ping(8).await;
        client.refused(9).await;
        let notice =
            json!({"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info","data":"waiting"}});
        desktop.get_mut().write_all(format!("{notice}\n").as_bytes()).await.unwrap();
        assert_eq!(client.reply().await, notice);
        client.cancel(7).await;
        assert!(desktop.next_line().await.unwrap().is_none());
        client.refused(10).await;
        // Leaving stdio while waiting for the next editor must also release the bridge.
        drop(listener);
        client.call(11, "project.list").await;
        client.ping(12).await;
    })
    .await;
}

#[tokio::test]
async fn cancelling_the_first_tool_during_handshake_never_delivers_it() {
    with_bridge("first", async |key, client| {
        let mut listener = Listener::bind(key, Endpoint::Mcp).unwrap();
        client.call(2, "project.save").await;
        let mut desktop = BufReader::new(listener.accept().await.unwrap()).lines();
        assert!(desktop.next_line().await.unwrap().unwrap().contains("initialize"));
        client.ping(3).await;
        client.cancel(2).await;
        assert!(desktop.next_line().await.unwrap().is_none());
        client.refused(4).await;
    })
    .await;
}

#[tokio::test]
async fn disabling_access_cancels_an_unfinished_handshake_even_after_reenable() {
    let (events, received) = mpsc::channel();
    let shared = Arc::new(Shared {
        connections: Mutex::new(HashMap::new()),
        events,
        wake: Arc::new(|| {}),
        splitting: Default::default(),
    });
    let (enabled, access) = watch::channel(true);
    let (_client, stream) = tokio::io::duplex(4096);
    let handshake = serve_agent(1, Box::new(stream), mpsc::channel().0, shared.clone(), access);
    tokio::pin!(handshake);
    tokio::select! {
        biased;
        () = &mut handshake => panic!("handshake should wait for the client"),
        () = std::future::ready(()) => {}
    }
    enabled.send(false).unwrap();
    enabled.send(true).unwrap();
    tokio::select! {
        biased;
        () = &mut handshake => {}
        () = std::future::ready(()) => panic!("old handshake survived access revocation"),
    }
    assert!(received.try_recv().is_err());
    assert!(shared.connections().is_empty());
}

#[tokio::test]
async fn reenable_discards_an_already_waiting_connection() {
    let (enabled, mut access) = watch::channel(true);
    enabled.send(false).unwrap();
    enabled.send(true).unwrap();
    assert_eq!(accept_while_enabled(&mut access, std::future::ready(1)).await, None);
    assert_eq!(accept_while_enabled(&mut access, std::future::ready(2)).await, Some(2));
}

fn test_endpoints() -> (AppEndpoints, watch::Receiver<bool>, Arc<Notify>) {
    let (job_sender, jobs) = mpsc::channel();
    let (events_tx, events) = mpsc::channel();
    let (enabled, access) = watch::channel(true);
    let wake = Arc::new(Notify::new());
    let signal = wake.clone();
    let app = AppEndpoints {
        runtime: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
        shared: Arc::new(Shared {
            connections: Mutex::new(HashMap::new()),
            events: events_tx,
            wake: Arc::new(move || signal.notify_one()),
            splitting: Default::default(),
        }),
        jobs,
        job_sender,
        pending: Default::default(),
        events,
        opens: mpsc::channel().1,
        enabled,
    };
    (app, access, wake)
}

#[test]
fn revocation_blocks_queued_edits_and_cleans_up_pending_work_once() {
    enum Revoke {
        Disconnect,
        Disable,
        Reapprove,
    }
    for revoke in [Revoke::Disconnect, Revoke::Disable, Revoke::Reapprove] {
        let (app, _access, wake) = test_endpoints();
        let connect = |id| {
            let (sender, consent) = watch::channel(Consent::Allowed);
            app.shared.connections().insert(
                id,
                Connection {
                    verified_codex: false,
                    launcher_pin: None,
                    studio_key: None,
                    client: "test".into(),
                    consent: sender,
                    end: Arc::new(Notify::new()),
                },
            );
            AppHost {
                desktop: Default::default(),
                jobs: app.job_sender.clone(),
                wake: app.shared.wake.clone(),
                consent,
                splitting: Default::default(),
            }
        };
        let host = connect(1);
        let other = connect(2);
        let mut projects = Projects::new();
        projects.add(suhina_session::Session::new(suhina_session::blank_project()), None).unwrap();
        let snapshot = |projects: &mut Projects| {
            let session = projects.session_mut(None).unwrap();
            (session.project().clone(), session.undo_steps())
        };
        let before = snapshot(&mut projects);
        let add_track =
            |projects: &mut Projects| projects.execute("track.add", &json!({"kind":"audio"})).map_err(String::from);
        let (events, observed) = mpsc::channel();
        let worker = host.clone();
        let pending = app.runtime.spawn(async move {
            worker
                .poll(move |_, cancelled| {
                    events.send(cancelled).unwrap();
                    cancelled.then_some(Err::<(), _>("released".into()))
                })
                .await
        });
        app.runtime.block_on(wake.notified());
        assert_eq!(app.run_jobs(&mut projects), 1);
        assert!(!observed.try_recv().unwrap());
        // Drain the frame wake before waiting for the second job.
        app.runtime.block_on(wake.notified());
        let edit = app.runtime.spawn(async move { host.run(add_track).await });
        app.runtime.block_on(wake.notified());
        match revoke {
            Revoke::Disable => {
                app.set_enabled(false);
                app.set_enabled(true);
            }
            Revoke::Disconnect => app.disconnect(1),
            Revoke::Reapprove => {
                app.reask_allowed();
                app.answer(1, true);
            }
        }
        // Neither response future has been dropped.
        assert_eq!(app.run_jobs(&mut projects), 2);
        assert_eq!(app.run_jobs(&mut projects), 0);
        assert!(observed.try_recv().unwrap());
        assert_eq!(app.runtime.block_on(pending).unwrap().unwrap_err(), "released");
        assert_eq!(app.runtime.block_on(edit).unwrap().unwrap_err(), "the request was cancelled");
        assert_eq!(snapshot(&mut projects), before);
        if matches!(revoke, Revoke::Disconnect) {
            let allowed = app.runtime.spawn(async move { other.run(add_track).await });
            app.runtime.block_on(wake.notified());
            assert_eq!(app.run_jobs(&mut projects), 1);
            app.runtime.block_on(allowed).unwrap().unwrap();
            assert_eq!(snapshot(&mut projects).0.tracks.len(), before.0.tracks.len() + 1);
        }
    }
}

#[test]
fn stale_approval_cannot_revive_one_of_two_same_name_clients() {
    let (app, access, wake) = test_endpoints();
    // With the runtime paused between calls, cleanup cannot race the late answer.
    let _clients = [1, 2].map(|id| {
        app.runtime.block_on(async {
            let (mut client, server) = tokio::io::duplex(65536);
            let session = tokio::spawn(serve_agent(
                id,
                Box::new(server),
                app.job_sender.clone(),
                app.shared.clone(),
                access.clone(),
            ));
            let hello = json!({"jsonrpc":"2.0","method":"initialize","id":1,"params":{
                "protocolVersion":"2025-06-18","clientInfo":{"name":"same","version":"1"},"capabilities":{}}});
            client.write_all(format!("{hello}\n").as_bytes()).await.unwrap();
            client.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap();
            tokio::select! {
                () = wake.notified() => {}
                result = session => panic!("session ended before approval: {result:?}"),
            }
            assert!(matches!(app.events.try_recv(), Ok(AppEvent::Ask { connection, .. }) if connection == id));
            app.answer(id, true);
            client
        })
    });
    assert_eq!(app.connected().len(), 2);
    app.disconnect(1);
    app.answer(1, true);
    assert_eq!(app.connected().iter().map(|row| row.0).collect::<Vec<_>>(), vec![2]);
    app.answer(2, false);
    app.answer(2, true);
    assert!(app.connected().is_empty());
}
