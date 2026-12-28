// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! What a video that is about to connect does to the downloads in the background: it closes them at once, even with
//! the database busy, and nothing interrupted is lost.

use std::io::Read;
use std::net::TcpListener;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use iptv_app::Action;
use iptv_core::model::{Source, SourceKind};
use iptv_core::secrets::MemorySecretStore;
use iptv_net::NetConfig;
use iptv_runtime::{Runtime, RuntimeEvent};

/// A server that takes a request and never answers: reports when it arrives and when the client lets go.
fn silent_server() -> (String, mpsc::Receiver<&'static str>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let tx = tx.clone();
            thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                if !matches!(stream.read(&mut buffer), Ok(n) if n > 0) { return; }
                let _ = tx.send("request");
                while matches!(stream.read(&mut buffer), Ok(n) if n > 0) {}
                let _ = tx.send("closed");
            });
        }
    });
    (base, rx)
}

fn source(id: &str, url: &str) -> Source {
    Source { id: id.into(), name: format!("List {id}"), kind: SourceKind::M3uUrl, url: url.into(), username: None,
        secret_ref: None, user_agent: None, refresh_hours: None }
}

fn setup(url: &str) -> (tempfile::TempDir, Runtime, mpsc::Receiver<RuntimeEvent>) {
    let dir = tempfile::tempdir().unwrap();
    let rt = Runtime::open(&Runtime::db_path_in(dir.path()), Arc::new(MemorySecretStore::new()), NetConfig::default()).unwrap();
    let list = source("s1", url);
    rt.write(|st| st.add_source(&list).unwrap());
    rt.dispatch(Action::SourcesLoaded(vec![list]));
    let (tx, rx) = mpsc::channel();
    rt.set_listener(Some(Arc::new(move |event| { let _ = tx.send(event); })));
    (dir, rt, rx)
}

/// Holds the database writer (as a long import does) until the returned sender is used.
fn busy_database(rt: &Runtime) -> (mpsc::Sender<()>, thread::JoinHandle<()>) {
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let rt = rt.clone();
    let holder = thread::spawn(move || rt.write(|_| {
        locked_tx.send(()).unwrap();
        let _ = release_rx.recv_timeout(Duration::from_secs(20));
    }));
    locked_rx.recv().unwrap();
    (release_tx, holder)
}

/// Runs `work` on its own thread and says whether it returned within `limit`.
fn returns_within(limit: Duration, work: impl FnOnce() + Send + 'static) -> (bool, thread::JoinHandle<()>) {
    let (done_tx, done_rx) = mpsc::channel();
    let handle = thread::spawn(move || { work(); let _ = done_tx.send(()); });
    (done_rx.recv_timeout(limit).is_ok(), handle)
}

fn setting(rt: &Runtime, key: &str) -> Option<String> {
    rt.read(|st| st.get_setting(key).unwrap())
}

fn eventually(rt: &Runtime, key: &str, value: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while setting(rt, key).as_deref() != Some(value) && Instant::now() < deadline { thread::sleep(Duration::from_millis(20)); }
    assert_eq!(setting(rt, key).as_deref(), Some(value), "{key}");
}

#[test]
fn a_busy_database_does_not_delay_the_video() {
    let (base, server) = silent_server();
    let (_dir, rt, events) = setup(&format!("{base}/list"));

    // nothing running: the database is not even touched
    let (release, holder) = busy_database(&rt);
    let idle = rt.clone();
    let (quick, call) = returns_within(Duration::from_secs(2), move || idle.hold_for_playback(30));
    release.send(()).unwrap();
    holder.join().unwrap();
    call.join().unwrap();
    assert!(quick, "hold_for_playback waited for the database");
    rt.release_playback_hold();

    // a download waiting for the server: closed first, marked as deferred afterwards
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(server.recv_timeout(Duration::from_secs(10)), Ok("request"));
    let (release, holder) = busy_database(&rt);
    let busy = rt.clone();
    let (quick, call) = returns_within(Duration::from_secs(2), move || busy.hold_for_playback(30));
    let closed = server.recv_timeout(Duration::from_secs(2));
    release.send(()).unwrap();
    holder.join().unwrap();
    call.join().unwrap();
    assert!(quick, "hold_for_playback waited for the database");
    assert_eq!(closed, Ok("closed"));
    eventually(&rt, "fetch_deferred:s1", "1");
    assert!(rt.wait_idle(Duration::from_secs(20)));
    let drained: Vec<_> = events.try_iter().collect();
    assert!(
        drained.iter().any(|event| matches!(event, RuntimeEvent::SourceRefreshEnded { source_id } if source_id == "s1")),
        "expected SourceRefreshEnded when hold cancels active fetch, got {drained:?}",
    );
}

#[test]
fn a_list_started_as_the_video_opens_is_deferred_not_failed() {
    let (base, server) = silent_server();
    let (_dir, rt, events) = setup(&format!("{base}/list"));

    // the refresh passes the "is something playing?" check and waits for the database before starting its job
    let (release, holder) = busy_database(&rt);
    let starting = rt.clone();
    let refresh = thread::spawn(move || starting.dispatch(Action::RefreshSource("s1".into())));
    thread::sleep(Duration::from_millis(300));
    let video = rt.clone();
    let hold = thread::spawn(move || video.hold_for_playback(60));
    thread::sleep(Duration::from_millis(300));
    release.send(()).unwrap();
    holder.join().unwrap();
    refresh.join().unwrap();
    hold.join().unwrap();
    assert!(rt.wait_idle(Duration::from_secs(20)));

    assert_eq!(setting(&rt, "fetch_deferred:s1").as_deref(), Some("1"));
    assert!(events.try_iter().all(|event| !matches!(event, RuntimeEvent::SourceRefreshFailed { .. })));
    assert!(server.try_recv().is_err(), "nothing reaches the server while the video opens");
}

#[test]
fn a_guide_started_as_the_video_opens_is_deferred() {
    let (base, server) = silent_server();
    let (_dir, rt, events) = setup("http://127.0.0.1:9/list");
    let id = rt.write(|st| st.add_manual_epg_source("Guide", &format!("{base}/guide.xml")).unwrap().id);

    let (release, holder) = busy_database(&rt);
    let starting = rt.clone();
    let wanted = id.clone();
    let refresh = thread::spawn(move || starting.import_epg_source_async(wanted));
    thread::sleep(Duration::from_millis(300));
    let video = rt.clone();
    let hold = thread::spawn(move || video.hold_for_playback(60));
    thread::sleep(Duration::from_millis(300));
    release.send(()).unwrap();
    holder.join().unwrap();
    refresh.join().unwrap();
    hold.join().unwrap();
    assert!(rt.wait_idle(Duration::from_secs(20)));

    assert_eq!(setting(&rt, &format!("epg_deferred:{id}")).as_deref(), Some("1"));
    assert!(events.try_iter().all(|event| !matches!(event, RuntimeEvent::EpgFailed { .. })));
    assert!(server.try_recv().is_err());
}

#[test]
fn a_replaced_list_request_does_not_emit_ended_or_clear_busy_for_its_successor() {
    use std::io::Write;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (req_tx, req_rx) = mpsc::channel::<u32>();
    let (release2_tx, release2_rx) = mpsc::channel::<()>();
    thread::spawn(move || {
        let mut seq = 0u32;
        let mut release2 = Some(release2_rx);
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            seq += 1;
            let n = seq;
            let tx = req_tx.clone();
            let r2 = if n == 2 { release2.take() } else { None };
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                if !matches!(stream.read(&mut buf), Ok(k) if k > 0) { return; }
                let _ = tx.send(n);
                if let Some(rx) = r2 {
                    let _ = rx.recv_timeout(Duration::from_secs(10));
                    let body = "#EXTM3U\n#EXTINF:-1,Canal 1\nhttp://127.0.0.1/1.ts\n";
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                    let _ = stream.flush();
                } else {
                    while matches!(stream.read(&mut buf), Ok(k) if k > 0) {}
                }
            });
        }
    });

    let (_dir, rt, events) = setup(&format!("{base}/list.m3u"));
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(req_rx.recv_timeout(Duration::from_secs(5)), Ok(1));

    // Replace the in-flight request while #1 has not finished
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(req_rx.recv_timeout(Duration::from_secs(5)), Ok(2));

    // Let aborted request #1 finish cancelling while request #2 is still held open
    thread::sleep(Duration::from_millis(120));
    assert_eq!(rt.busy_sources(), vec!["s1".to_string()], "replaced job #1 must not clear busy while #2 runs");
    release2_tx.send(()).unwrap();
    assert!(rt.wait_idle(Duration::from_secs(20)));

    let drained: Vec<_> = events.try_iter().collect();
    assert!(
        !drained.iter().any(|e| matches!(e, RuntimeEvent::SourceRefreshEnded { source_id } if source_id == "s1")),
        "replaced request #1 emitted SourceRefreshEnded while #2 superseded it: {drained:?}",
    );
    assert!(
        drained.iter().any(|e| matches!(e, RuntimeEvent::SourceRefreshed { source_id, .. } if source_id == "s1")),
        "expected replacement #2 to succeed: {drained:?}",
    );
    assert_eq!(event_notice_counts(&drained, "s1"), (1, 1), "expected 1 start and 1 end: {drained:?}");
}

fn event_notice_counts(events: &[RuntimeEvent], source_id: &str) -> (usize, usize) {
    let started = events
        .iter()
        .filter(|e| matches!(e, RuntimeEvent::SourceRefreshStarted { source_id: id } if id == source_id))
        .count();
    let ended = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                RuntimeEvent::SourceRefreshed { source_id: id, .. }
                    | RuntimeEvent::SourceRefreshFailed { source_id: id, .. }
                    | RuntimeEvent::SourceRefreshEnded { source_id: id }
                    if id == source_id
            )
        })
        .count();
    (started, ended)
}

#[test]
fn replacement_cancelled_or_postponed_before_starting_still_ends_the_open_notice_once() {
    use std::io::Write;
    use iptv_core::model::Vod;
    use iptv_store::Catalog;

    let (base, server) = silent_server();
    // Server that holds IMDb requests open until told to answer 500 (so `wait_idle` exits cleanly after cancel).
    let imdb_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let imdb_base = format!("http://127.0.0.1:{}", imdb_listener.local_addr().unwrap().port());
    let (imdb_tx, imdb_reqs) = mpsc::channel::<mpsc::Sender<()>>();
    thread::spawn(move || {
        for stream in imdb_listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let tx = imdb_tx.clone();
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                if !matches!(stream.read(&mut buf), Ok(n) if n > 0) { return; }
                let (rel_tx, rel_rx) = mpsc::channel::<()>();
                let _ = tx.send(rel_tx);
                let _ = rel_rx.recv_timeout(Duration::from_secs(10));
                let _ = write!(stream, "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
                let _ = stream.flush();
            });
        }
    });

    let (_dir, rt, events) = setup(&format!("{base}/list.m3u"));

    // Seed 1 VOD item so imdb_start(false) enters network fetch and stays paused while held by `imdb_listener`.
    let mut cat = Catalog::default();
    cat.vod.push(Vod {
        id: "v1".into(),
        source_id: "s1".into(),
        title: "Teste".into(),
        cover: None,
        plot: None,
        year: None,
        rating: None,
        duration_secs: None,
        container: None,
        category_id: None,
        url: "http://127.0.0.1/v1.mp4".into(),
    });
    rt.write(|st| {
        st.refresh_source("s1", &cat).unwrap();
        st.set_setting("imdb.base_url", &imdb_base).unwrap();
    });

    // 1. Replacement cancelled before starting (`cancel_all`) after #1 already showed a notice.
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(server.recv_timeout(Duration::from_secs(10)), Ok("request"));
    rt.imdb_start(false);
    let rel1 = imdb_reqs.recv_timeout(Duration::from_secs(10)).unwrap();

    // Replacement #2 enters the `while imdb.running` wait before `run_fetch` and supersedes #1.
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(server.recv_timeout(Duration::from_secs(5)), Ok("closed"));
    rt.cancel_all();
    let _ = rel1.send(());
    assert!(rt.wait_idle(Duration::from_secs(20)));
    assert!(rt.busy_sources().is_empty());
    let batch1: Vec<_> = events.try_iter().collect();
    assert_eq!(
        event_notice_counts(&batch1, "s1"),
        (1, 1),
        "expected exactly one end for the shown notice on cancel_all, got {batch1:?}",
    );

    // 2. Replacement postponed (`hold_for_playback`) before starting after #1 already showed a notice.
    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(server.recv_timeout(Duration::from_secs(10)), Ok("request"));
    rt.imdb_start(false);
    let rel2 = imdb_reqs.recv_timeout(Duration::from_secs(10)).unwrap();

    rt.dispatch(Action::RefreshSource("s1".into()));
    assert_eq!(server.recv_timeout(Duration::from_secs(5)), Ok("closed"));
    rt.hold_for_playback(60);
    rt.cancel("imdb");
    let _ = rel2.send(());
    assert!(rt.wait_idle(Duration::from_secs(20)));
    assert!(rt.busy_sources().is_empty());
    let batch2: Vec<_> = events.try_iter().collect();
    assert_eq!(
        event_notice_counts(&batch2, "s1"),
        (1, 1),
        "expected exactly one end for the shown notice on playback hold, got {batch2:?}",
    );
}
