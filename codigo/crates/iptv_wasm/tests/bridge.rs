//! Testes nativos da lógica da ponte (o mesmo código roda em wasm32).

use iptv_wasm::engine::Engine;
use serde_json::{json, Value};

const M3U: &str = "#EXTM3U url-tvg=\"http://epg.example/guide.xml\"\n\
#EXTINF:-1 tvg-id=\"Canal Exemplo.br\" tvg-chno=\"5\" group-title=\"Abertos\" catchup=\"append\" catchup-days=\"3\" catchup-source=\"?utc={utc}\",Canal Cinco\n\
http://srv.example/live/5.m3u8\n\
#EXTINF:-1 tvg-id=\"news.br\" group-title=\"Notícias\",Canal Notícias\n\
http://srv.example/live/6.m3u8\n\
#EXTINF:-1 group-title=\"Notícias\",Canal Sem Numero\n\
http://srv.example/live/7.m3u8\n\
#EXTINF:-1 tvg-logo=\"http://img/x.jpg\" group-title=\"Ação\",Filme Teste\n\
http://srv.example/movie/u/p/10.mp4\n";

const XMLTV: &str = r#"<?xml version="1.0"?><tv>
<channel id="Canal Exemplo.br"><display-name>Canal Cinco</display-name></channel>
<channel id="news.br"><display-name>Canal Noticias</display-name></channel>
<programme start="20250101100000 +0000" stop="20250101110000 +0000" channel="Canal Exemplo.br"><title>Jornal</title><desc>Resumo</desc></programme>
<programme start="20250101110000 +0000" stop="20250101120000 +0000" channel="Canal Exemplo.br"><title>Novela</title></programme>
</tv>"#;

fn page(e: &Engine, kind: &str, cat: &str, off: usize, lim: usize) -> Value {
    e.items_page(kind, cat, off, lim).unwrap()
}

fn loaded() -> Engine {
    let mut e = Engine::new();
    e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    e
}

fn id_of_number(e: &Engine, n: u32) -> String {
    e.channel_by_number(n).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

fn act(e: &mut Engine, v: Value) -> Vec<Value> {
    serde_json::from_str(&e.dispatch(&v.to_string()).unwrap()).unwrap()
}

#[test]
fn carrega_m3u_e_separa_tipos() {
    let mut e = Engine::new();
    let r = e.load_m3u("s1", M3U.as_bytes(), None).unwrap();
    assert_eq!(r["live"], 3);
    assert_eq!(r["vod"], 1);
    assert_eq!(r["epg_urls"][0], "http://epg.example/guide.xml");
    assert_eq!(e.categories("live").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(e.categories("vod").unwrap()[0]["name"], "Ação");
}

#[test]
fn paginacao_numeracao_e_busca() {
    let mut e = loaded();
    let p = page(&e, "live", "", 0, 2);
    assert_eq!(p["total"], 3);
    assert_eq!(p["items"].as_array().unwrap().len(), 2);
    // número explícito preservado; os demais recebem sequência sem colisão
    assert_eq!(e.channel_by_number(5).unwrap()["name"], "Canal Cinco");
    assert_eq!(e.channel_by_number(1).unwrap()["name"], "Canal Notícias");
    assert!(e.channel_by_number(999).is_none());
    assert_eq!(e.search("noticias", 10)[0]["name"], "Canal Notícias");
    assert_eq!(e.search("filme", 10)[0]["kind"], "vod");
}

#[test]
fn m3u_em_blocos_equivale_a_inteiro() {
    let mut big = String::from("#EXTM3U\n");
    for i in 0..500 {
        big.push_str(&format!(
            "#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"G{}\",Canal {i}\nhttp://x/live/{i}.ts\n",
            i % 7
        ));
    }
    let mut a = Engine::new();
    let mut b = Engine::new();
    a.load_m3u("s", big.as_bytes(), None).unwrap();
    b.load_m3u_chunked("s", big.as_bytes(), None, 1000).unwrap();
    assert_eq!(a.counts()["live"], 500);
    assert_eq!(b.counts()["live"], 500);
    assert_eq!(page(&a, "live", "", 250, 5), page(&b, "live", "", 250, 5));
    assert_eq!(a.categories("live").unwrap().as_array().unwrap().len(), 7);
}

#[test]
fn epg_agora_proximo_janela_e_gzip() {
    let mut e = loaded();
    let st = e.import_xmltv(XMLTV.as_bytes(), 0, 0).unwrap();
    assert_eq!(st["kept"], 2);
    assert!(st["matched"].as_u64().unwrap() >= 1);
    let id = id_of_number(&e, 5);
    let now = 1_735_727_400; // 2025-01-01 10:30 UTC
    let nn = e.now_next(std::slice::from_ref(&id), now);
    assert_eq!(nn[&id]["now"]["t"], "Jornal");
    assert_eq!(nn[&id]["next"]["t"], "Novela");
    let w = e.epg_window(std::slice::from_ref(&id), now, now + 7200);
    assert_eq!(w[&id].as_array().unwrap().len(), 2);

    let st = e.import_xmltv(&gzip(XMLTV.as_bytes()), 0, 0).unwrap();
    assert_eq!(st["kept"], 2);
}

#[test]
fn poda_do_epg_por_janela() {
    let mut e = loaded();
    let st = e.import_xmltv(XMLTV.as_bytes(), 1_735_729_300, 0).unwrap();
    assert_eq!(st["kept"], 1);
}

#[test]
fn reproducao_e_catchup() {
    let e = loaded();
    let id = id_of_number(&e, 5);
    let r = e.playback_request(&id).unwrap();
    assert_eq!(r["url"], "http://srv.example/live/5.m3u8");
    assert_eq!(r["live"], true);
    let now = 1_735_727_400;
    let url = e.catchup_url(&id, now - 3600, now - 1800, now).unwrap();
    assert!(
        url.starts_with("http://srv.example/live/5.m3u8?utc="),
        "{url}"
    );
    let id1 = id_of_number(&e, 1);
    assert!(e.catchup_url(&id1, now - 3600, now, now).is_err());
}

#[test]
fn favoritos_progresso_e_continuar() {
    let mut e = loaded();
    let vod = page(&e, "vod", "", 0, 1)["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(e.toggle_favorite(&vod));
    assert_eq!(page(&e, "vod", "__fav", 0, 10)["total"], 1);
    e.set_progress(&vod, 600, 7200, 1000);
    assert_eq!(e.continue_watching(5).as_array().unwrap().len(), 1);
    e.set_progress(&vod, 7100, 7200, 2000); // >95%: concluído
    assert!(e.continue_watching(5).as_array().unwrap().is_empty());
    let saved = e.user_json();
    let mut other = loaded();
    other.load_user_json(&saved).unwrap();
    assert_eq!(other.favorites(5).as_array().unwrap().len(), 1);
    assert!(!e.toggle_favorite(&vod));
}

#[test]
fn parental_oculta_e_libera() {
    let mut e = loaded();
    e.set_pin("1234", "salt").unwrap();
    assert!(e.set_pin("12", "s").is_err());
    let cat = e.categories("live").unwrap()[1]["id"]
        .as_str()
        .unwrap()
        .to_string();
    e.set_category_locked(&cat, true);
    e.lock_now();
    assert_eq!(page(&e, "live", &cat, 0, 10)["locked"], true);
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 1);
    assert!(e.search("noticias", 5).as_array().unwrap().is_empty());
    assert!(!e.unlock("0000"));
    assert!(e.unlock("1234"));
    assert_eq!(page(&e, "live", "", 0, 10)["total"], 3);
}

#[test]
fn xtream_a_partir_de_json_ja_baixado() {
    let mut e = Engine::new();
    let b = "http://p.example:8080";
    let cats = r#"[{"category_id":"1","category_name":"Esportes"}]"#;
    let live = r#"[{"num":1,"name":"Esporte 1","stream_id":101,"category_id":"1","epg_channel_id":"e1","tv_archive":1,"tv_archive_duration":"2"}]"#;
    e.load_xtream("x", b, "u", "p", "live", cats, live).unwrap();
    let id = page(&e, "live", "", 0, 1)["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(id, "x:101");
    assert_eq!(
        e.playback_request(&id).unwrap()["url"],
        "http://p.example:8080/live/u/p/101.ts"
    );
    let vod = r#"[{"name":"Filme","stream_id":7,"category_id":"1","container_extension":"mkv"}]"#;
    e.load_xtream("x", b, "u", "p", "vod", cats, vod).unwrap();
    assert_eq!(
        e.playback_request("x:7").unwrap()["url"],
        "http://p.example:8080/movie/u/p/7.mkv"
    );
    let series = r#"[{"series_id":9,"name":"Serie","category_id":"1"}]"#;
    e.load_xtream("x", b, "u", "p", "series", cats, series)
        .unwrap();
    assert_eq!(e.series_info("x:9").unwrap()["loaded"], false);
    let info = r#"{"info":{"name":"Serie","plot":"Trama"},"episodes":{"1":[{"id":"55","episode_num":1,"title":"Piloto","container_extension":"mp4"}],"2":[{"id":"56","episode_num":1,"title":"Volta","container_extension":"mp4"}]}}"#;
    assert_eq!(e.load_series_info("x:9", info).unwrap(), 2);
    let si = e.series_info("x:9").unwrap();
    assert_eq!(si["seasons"].as_array().unwrap().len(), 2);
    let ep = si["seasons"][0]["episodes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        e.playback_request(&ep).unwrap()["url"],
        "http://p.example:8080/series/u/p/55.mp4"
    );
    assert!(e
        .load_xtream("x", "b", "u", "p", "nada", "[]", "[]")
        .is_err());
}

#[test]
fn dispatch_onboarding_fonte_reproducao_e_ch() {
    let mut e = loaded();
    assert_eq!(e.snapshot()["screen"], "onboarding");
    act(&mut e, json!({"type":"onboarding_skip"}));
    assert_eq!(e.snapshot()["screen"], "home");
    let fx = act(
        &mut e,
        json!({"type":"add_source","source":{
        "id":"s1","name":"Minha","kind":"m3u_url","url":"http://srv.example/a.m3u?password=zzz",
        "username":null,"secret_ref":null,"user_agent":"UA/1","refresh_hours":null}}),
    );
    let tipos: Vec<&str> = fx.iter().map(|f| f["type"].as_str().unwrap()).collect();
    assert!(tipos.contains(&"persist_sources") && tipos.contains(&"fetch_source"));
    // o snapshot nunca expõe a senha embutida na URL
    assert!(!e.snapshot().to_string().contains("zzz"));
    let id = id_of_number(&e, 5);
    let fx = act(&mut e, json!({"type":"play_item","id":id}));
    let play = fx.iter().find(|f| f["type"] == "play").unwrap();
    assert_eq!(play["url"], "http://srv.example/live/5.m3u8");
    assert_eq!(e.snapshot()["screen"], "player");
    assert_eq!(
        e.playback_request(&id).unwrap()["headers"]["User-Agent"],
        "UA/1"
    );
    let fx = act(&mut e, json!({"type":"key","key":"ch_up"}));
    assert!(fx.iter().any(|f| f["type"] == "play"));
    act(&mut e, json!({"type":"key","key":"5"}));
    assert_eq!(e.snapshot()["entry"], "5");
    let fx = act(&mut e, json!({"type":"key","key":"ok"}));
    assert!(fx
        .iter()
        .any(|f| f["type"] == "play" && f["url"] == "http://srv.example/live/5.m3u8"));
    act(&mut e, json!({"type":"key","key":"back"}));
    assert_eq!(e.snapshot()["screen"], "home");
    assert!(e.dispatch(r#"{"type":"nada"}"#).is_err());
}

#[test]
fn configuracoes_exportar_e_importar() {
    let mut e = loaded();
    let fx = act(
        &mut e,
        json!({"type":"set_settings","patch":{"light_mode":true,"playback":{"buffer_ms":9000}}}),
    );
    assert!(fx.iter().any(|f| f["type"] == "persist_settings"));
    let s = e.snapshot();
    assert_eq!(s["settings"]["light_mode"], true);
    assert_eq!(s["settings"]["buffer_ms"], 9000);
    act(&mut e, json!({"type":"set_language","lang":"es"}));
    assert_eq!(e.snapshot()["settings"]["language"], "es");
    let cfg = json!({"version":1,"sources":[{"id":"z","name":"Z","kind":"xtream","url":"http://h",
        "username":"u","user_agent":null,"refresh_hours":null,"secret_required":true}],
        "preferences":{"ui_language":"en"}});
    let fx = act(
        &mut e,
        json!({"type":"import_config","json":cfg.to_string()}),
    );
    assert!(fx.iter().any(|f| f["type"] == "config_imported"));
    assert_eq!(e.snapshot()["sources"][0]["id"], "z");
    assert_eq!(e.snapshot()["settings"]["language"], "en");
    assert!(e.export_config().contains("\"version\""));
    let s = e.settings_json();
    act(
        &mut e,
        json!({"type":"settings_loaded","settings":serde_json::from_str::<Value>(&s).unwrap()}),
    );
}

#[test]
fn remover_fonte_limpa_catalogo() {
    let mut e = loaded();
    act(&mut e, json!({"type":"remove_source","id":"s1"}));
    assert_eq!(e.counts()["live"], 0);
    assert_eq!(e.counts()["vod"], 0);
}

#[test]
fn url_da_api_xtream() {
    let u = Engine::xtream_api_url(
        "http://h.example:8080/",
        "u",
        "p&q",
        Some("get_live_streams"),
        &[("category_id".into(), "3".into())],
    )
    .unwrap();
    assert_eq!(
        u,
        "http://h.example:8080/player_api.php?username=u&password=p%26q&action=get_live_streams&category_id=3"
    );
    assert!(Engine::xtream_api_url("nada", "u", "p", None, &[]).is_err());
}
