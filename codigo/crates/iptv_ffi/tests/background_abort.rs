// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Antes de abrir um vídeo, os downloads de fundo têm de soltar a conexão mesmo com o servidor calado.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iptv_ffi::{Engine, SecretStore};

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl SecretStore for Vault {
    fn set(&self, key: String, secret: String) -> bool {
        self.0.lock().unwrap().insert(key, secret);
        true
    }
    fn get(&self, key: String) -> Option<String> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn delete(&self, key: String) -> bool {
        self.0.lock().unwrap().remove(&key).is_some()
    }
}

/// Recebe o pedido e nunca responde: os cabeçalhos ficam presos. Entrega cada conexão ao teste.
fn silent_server() -> (String, Receiver<TcpStream>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (send, receive) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut request = [0u8; 2048];
            if stream.read(&mut request).is_err() || send.send(stream).is_err() {
                break;
            }
        }
    });
    (url, receive)
}

/// A conexão foi fechada pelo programa? Espera só o tempo de o aviso atravessar a máquina.
fn closed(stream: &mut TcpStream) -> bool {
    stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    match stream.read(&mut [0u8; 64]) {
        Ok(read) => read == 0,
        Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
    }
}

fn engine() -> (tempfile::TempDir, Arc<Engine>) {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "test".into()).unwrap();
    (dir, engine)
}

fn call(engine: &Engine, method: &str, args: serde_json::Value) -> String {
    engine.web_call(method.into(), args.to_string())
}

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn playback_closes_a_guide_download_that_is_waiting_for_headers() {
    let (_dir, engine) = engine();
    let (url, connections) = silent_server();
    call(&engine, "epg_add_source", serde_json::json!(["Guide", format!("{url}/epg.xml")]));
    let mut guide = connections.recv_timeout(WAIT).expect("guide request");

    call(&engine, "epg_hold", serde_json::json!([]));
    assert!(closed(&mut guide), "the guide connection stayed open while the video was about to start");
    assert!(connections.recv_timeout(Duration::from_millis(500)).is_err(), "no new request while playing");

    // um servidor de verdade fecha o lado dele ao ver o fim do pedido
    drop(guide);
    // o corte não conta como falha do guia, e ele volta quando nada mais toca
    assert!(!call(&engine, "epg_sources_json", serde_json::json!([])).contains("\"last_error\":\""));
    call(&engine, "epg_refresh_if_stale", serde_json::json!([]));
    connections.recv_timeout(WAIT).expect("the guide is downloaded after playback");
}

#[test]
fn playback_closes_and_defers_a_list_download() {
    let (_dir, engine) = engine();
    let (url, connections) = silent_server();
    let add = serde_json::json!({"type": "add_source", "source": {"id": "list", "name": "List", "kind": "m3u_url", "url": format!("{url}/list.m3u")}});
    call(&engine, "dispatch", serde_json::json!([add.to_string()]));
    let mut list = connections.recv_timeout(WAIT).expect("list request");

    call(&engine, "epg_hold", serde_json::json!([]));
    assert!(closed(&mut list), "the list connection stayed open while the video was about to start");

    // pedido feito durante a reprodução ou gravação fica para depois
    let id = serde_json::from_str::<serde_json::Value>(&call(&engine, "snapshot_json", serde_json::json!([]))[1..]).unwrap()["sources"][0]["id"].clone();
    call(&engine, "dispatch", serde_json::json!([serde_json::json!({"type": "refresh_source", "id": id}).to_string()]));
    assert!(connections.recv_timeout(Duration::from_millis(500)).is_err(), "no request while playing");
    call(&engine, "epg_refresh_if_stale", serde_json::json!([]));
    connections.recv_timeout(WAIT).expect("the list is downloaded after playback");
}

#[test]
fn asking_for_the_list_again_drops_the_request_it_replaces() {
    let (_dir, engine) = engine();
    let (url, connections) = silent_server();
    let add = serde_json::json!({"type": "add_source", "source": {"id": "list", "name": "List", "kind": "m3u_url", "url": format!("{url}/list.m3u")}});
    call(&engine, "dispatch", serde_json::json!([add.to_string()]));
    let mut first = connections.recv_timeout(WAIT).expect("list request");
    let id = serde_json::from_str::<serde_json::Value>(&call(&engine, "snapshot_json", serde_json::json!([]))[1..]).unwrap()["sources"][0]["id"].clone();

    call(&engine, "dispatch", serde_json::json!([serde_json::json!({"type": "refresh_source", "id": id}).to_string()]));
    let _second = connections.recv_timeout(WAIT).expect("the new request");
    assert!(closed(&mut first), "two connections to the same server");
}
