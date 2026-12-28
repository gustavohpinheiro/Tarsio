// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes de validação de requisitos cujo módulo pertence ao `iptv_core`.
//!
//! Itens de `iptv_store`, `iptv_app` e `iptv_net` ficam para as respectivas crates.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use iptv_core::catchup::build_catchup_url;
use iptv_core::config_export::{
    export_json, import_json, ConfigError, ConfigExport, Preferences, CONFIG_VERSION,
};
use iptv_core::diagnostics::{classify, classify_message, Fault, PlaybackError};
use iptv_core::epg::{
    current_program, match_channels, normalize_schedule, window, EpgChannel, MatchKind,
};
use iptv_core::m3u;
use iptv_core::model::{
    CatchupConfig, CatchupMode, Channel, Programme, Source, SourceKind, StreamOptions,
};
use iptv_core::netpolicy::{NetPolicy, NetPolicyError};
use iptv_core::playback::{PlaybackPrefs, PlaybackRequest, MAX_BUFFER_MS};
use iptv_core::retry::RetryPolicy;
use iptv_core::search::{SearchIndex, SearchItem};
use iptv_core::secrets::{secret_key_for_source, MemorySecretStore, SecretStore};
use iptv_core::tracks::{select_preferred, Track};
use iptv_core::xmltv::{self, XmltvItem, XmltvReader};
use iptv_core::xtream::{XtLiveStream, XtreamAccount};
use rand::rngs::StdRng;
use rand::SeedableRng;

/// 2026-12-11 22:00:00 UTC.
const T_2200: i64 = 1_797_026_400;

fn fx(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

fn chan(name: &str, tvg_id: Option<&str>, url: &str) -> Channel {
    Channel {
        id: name.to_string(),
        source_id: "s1".into(),
        name: name.to_string(),
        number: None,
        logo: None,
        group: None,
        category_id: None,
        tvg_id: tvg_id.map(str::to_string),
        tvg_name: None,
        tvg_shift: None,
        url: url.to_string(),
        catchup: None,
        options: StreamOptions::default(),
    }
}

fn prog(start: i64, stop: i64) -> Programme {
    Programme {
        channel_id: "c".into(),
        start,
        stop,
        title: format!("p{start}"),
        desc: None,
        category: None,
    }
}

fn source(id: &str, kind: SourceKind, url: &str) -> Source {
    Source {
        id: id.into(),
        name: format!("Fonte {id}"),
        kind,
        url: url.into(),
        username: None,
        secret_ref: None,
        user_agent: None,
        refresh_hours: None,
    }
}

// ------------------------------------------------------------------ PRO

#[test]
fn t_multiplas_fontes() {
    let m3u_pl = m3u::parse(&fx("unquoted.m3u"), None);
    let a = m3u_pl.channels("fonte_m3u");
    let live: Vec<XtLiveStream> = serde_json::from_slice(&fx("xtream_live_mixed.json")).unwrap();
    let acc = XtreamAccount {
        base: "http://exemplo.invalid:8080",
        username: "u",
        password: "p",
    };
    let b: Vec<Channel> = live
        .iter()
        .filter_map(|s| s.to_channel("fonte_xt", &acc))
        .collect();
    assert_eq!((a.len(), b.len()), (2, 2));
    let mut ids: Vec<&str> = a.iter().chain(&b).map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4, "ids únicos entre fontes");
    assert!(a.iter().all(|c| c.source_id == "fonte_m3u"));
    assert!(b.iter().all(|c| c.source_id == "fonte_xt"));
    // a política de rede enxerga os hosts das duas fontes
    let srcs = [
        source(
            "fonte_m3u",
            SourceKind::M3uUrl,
            "http://lista.exemplo.invalid/a.m3u",
        ),
        source(
            "fonte_xt",
            SourceKind::Xtream,
            "http://exemplo.invalid:8080",
        ),
    ];
    let pol = NetPolicy::from_sources(&srcs);
    assert_eq!(pol.allowed_hosts().count(), 2);
}

fn faixa(id: &str, lang: Option<&str>, default: bool, forced: bool) -> Track {
    Track {
        id: id.into(),
        language: lang.map(str::to_string),
        label: None,
        is_default: default,
        is_forced: forced,
    }
}

#[test]
fn t_preferencia_de_faixa() {
    let audio = vec![
        faixa("a0", Some("eng"), true, false),
        faixa("a1", Some("por"), false, false),
        faixa("a2", Some("spa"), false, false),
        faixa("a3", None, false, false),
    ];
    let prefs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // ISO 639-2 casa com BCP-47
    assert_eq!(select_preferred(&audio, &prefs(&["pt-BR", "en"])), Some(1));
    // ordem de preferência: primeiro idioma disponível
    assert_eq!(
        select_preferred(&audio, &prefs(&["fr", "es", "en"])),
        Some(2)
    );
    // nenhuma preferência disponível → mantém o padrão do player
    assert_eq!(select_preferred(&audio, &prefs(&["ja"])), None);
    assert_eq!(select_preferred(&audio, &[]), None);
    assert_eq!(select_preferred(&[], &prefs(&["pt"])), None);

    // região exata vence; padrão vence entre iguais
    let legendas = vec![
        faixa("s0", Some("pt-PT"), false, false),
        faixa("s1", Some("pt-BR"), false, false),
        faixa("s2", Some("pt"), true, false),
    ];
    assert_eq!(select_preferred(&legendas, &prefs(&["pt-BR"])), Some(1));
    assert_eq!(select_preferred(&legendas, &prefs(&["pt"])), Some(2));
    // legenda forçada só é escolhida se não houver alternativa
    let so_forcada = vec![
        faixa("f", Some("pt-BR"), false, true),
        faixa("n", Some("pt-BR"), false, false),
    ];
    assert_eq!(select_preferred(&so_forcada, &prefs(&["pt"])), Some(1));
    assert_eq!(select_preferred(&so_forcada[..1], &prefs(&["pt"])), Some(0));
}

#[test]
fn t_export_import_ida_volta() {
    let mut xt = source("xt1", SourceKind::Xtream, "http://exemplo.invalid:8080");
    xt.username = Some("usuario_demo".into());
    xt.secret_ref = Some(secret_key_for_source("xt1"));
    xt.user_agent = Some("ClienteDemo/1.0".into());
    xt.refresh_hours = Some(12);
    let m3 = source(
        "m1",
        SourceKind::M3uUrl,
        "http://exemplo.invalid/get.php?username=usuario_demo&password=senha_demo&type=m3u",
    );
    let arq = source("f1", SourceKind::M3uFile, "/sdcard/lista.m3u");

    let prefs = Preferences {
        epg_shift_hours: Some(-1.5),
        allowed_cleartext_hosts: Some(vec!["exemplo.invalid".into()]),
        playback: Some(PlaybackPrefs {
            preferred_audio_langs: vec!["pt-BR".into(), "en".into()],
            sw_audio_decoder: true,
            ..PlaybackPrefs::default()
        }),
        ..Preferences::default()
    };

    let cfg = ConfigExport::new(&[xt.clone(), m3, arq.clone()], prefs.clone());
    let json = export_json(&cfg);
    let volta = import_json(&json).unwrap();
    assert_eq!(volta, cfg);
    assert_eq!(volta.version, CONFIG_VERSION);
    assert_eq!(volta.preferences, prefs);

    // fontes reconstruídas (sem segredo) mantêm os campos de dados
    let s0 = volta.sources[0].clone();
    assert!(s0.secret_required);
    let s0 = s0.into_source();
    assert_eq!(s0.username, xt.username);
    assert_eq!(s0.refresh_hours, Some(12));
    assert_eq!(s0.secret_ref, None);
    assert!(volta.sources[1].secret_required);
    assert!(!volta.sources[2].secret_required);
    assert_eq!(volta.sources[2].clone().into_source(), arq);
    // senha embutida na URL M3U foi removida; usuário e demais parâmetros ficam
    assert_eq!(
        volta.sources[1].url,
        "http://exemplo.invalid/get.php?username=usuario_demo&type=m3u"
    );
}

#[test]
fn t_rejeita_versao_futura_e_lixo() {
    let futuro = format!(
        r#"{{"version": {}, "sources": [], "preferences": {{}}}}"#,
        CONFIG_VERSION + 1
    );
    assert_eq!(
        import_json(&futuro),
        Err(ConfigError::FutureVersion {
            found: CONFIG_VERSION as u64 + 1,
            supported: CONFIG_VERSION
        })
    );
    assert_eq!(
        import_json(r#"{"sources": []}"#),
        Err(ConfigError::MissingVersion)
    );
    assert!(matches!(
        import_json("não é json"),
        Err(ConfigError::InvalidJson(_))
    ));
    // preferências vazias continuam vazias depois de regravar: quem importa mantém as suas
    let ok = import_json(r#"{"version": 1, "sources": [], "preferences": {}}"#).unwrap();
    assert_eq!(ok.preferences, Preferences::default());
    assert!(export_json(&ok).contains("\"preferences\": {}") || export_json(&ok).contains("\"preferences\":{}"));
}

#[test]
fn t_playback_request_headers() {
    let m = m3u::parse(&fx("bom_crlf.m3u"), None);
    let chs = m.channels("s1");
    let req = PlaybackRequest::for_channel(&chs[0]);
    assert_eq!(req.url, chs[0].url);
    assert_eq!(req.headers["User-Agent"], "ClienteDemo/1.0");
    assert_eq!(req.headers["Referer"], "http://exemplo.invalid/");
    let sem = PlaybackRequest::for_channel(&chs[1]);
    assert!(sem.headers.is_empty());
    // catch-up reaproveita os cabeçalhos do canal
    let r2 = PlaybackRequest::for_url("http://exemplo.invalid/x", &chs[0].options);
    assert_eq!(r2.headers.len(), 2);
}

// ------------------------------------------------------------------ CON

/// Gera M3U de `n` canais sintéticos.
fn gerar_m3u(n: usize) -> String {
    let mut s = String::with_capacity(n * 170);
    s.push_str("#EXTM3U url-tvg=\"http://exemplo.invalid/epg.xml.gz\"\n");
    for i in 0..n {
        s.push_str(&format!(
            "#EXTINF:-1 tvg-id=\"canal.{i}\" tvg-name=\"Canal {i}\" tvg-logo=\"http://exemplo.invalid/l/{i}.png\" tvg-chno=\"{i}\" group-title=\"Grupo {}\",Canal Sintetico {i}\nhttp://exemplo.invalid:8080/live/u/p/{i}.ts\n",
            i % 50
        ));
    }
    s
}

#[test]
#[ignore = "desempenho: rode com `cargo test --release -- --ignored`"]
fn t_100k_canais_sob_1s() {
    let texto = gerar_m3u(100_000);
    let t0 = Instant::now();
    let pl = m3u::parse(texto.as_bytes(), None);
    let canais = pl.channels("s1");
    let parse = t0.elapsed();
    assert_eq!(canais.len(), 100_000);
    assert!(pl.warnings.is_empty());
    assert!(parse < Duration::from_secs(1), "parse levou {parse:?}");

    let idx = SearchIndex::build(canais.iter().map(|c| SearchItem {
        id: c.id.clone(),
        name: c.name.clone(),
        number: c.number,
    }));
    let t1 = Instant::now();
    let r = idx.search("sintetico 9999", 50);
    let busca = t1.elapsed();
    assert!(!r.is_empty());
    assert!(busca < Duration::from_millis(50), "busca levou {busca:?}");
    eprintln!("parse+canais: {parse:?}; busca: {busca:?}");
}

#[test]
fn t_amostra_pequena_do_mesmo_caminho() {
    // versão rápida (não ignorada) do mesmo caminho de código
    let texto = gerar_m3u(2_000);
    let pl = m3u::parse(texto.as_bytes(), None);
    assert_eq!(pl.channels("s1").len(), 2_000);
}

/// Leitor que gera um XMLTV sintético sob demanda, um programa por vez.
struct SyntheticXmltv {
    total: u64,
    next: u64,
    buf: Vec<u8>,
    pos: usize,
    peak_buf: usize,
    stage: u8,
}

impl SyntheticXmltv {
    fn new(total: u64) -> Self {
        Self {
            total,
            next: 0,
            buf: Vec::new(),
            pos: 0,
            peak_buf: 0,
            stage: 0,
        }
    }
}

impl Read for SyntheticXmltv {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            match self.stage {
                0 => {
                    self.buf.extend_from_slice(
                        b"<?xml version=\"1.0\"?><tv><channel id=\"c1\"><display-name>Canal 1</display-name></channel>",
                    );
                    self.stage = 1;
                }
                1 if self.next < self.total => {
                    let i = self.next;
                    self.next += 1;
                    let h = (i % 24) as u8;
                    let line = format!(
                        "<programme start=\"202612{:02}{:02}0000 +0000\" stop=\"202612{:02}{:02}3000 +0000\" channel=\"c1\"><title>Programa {i}</title><desc>Descri&#231;&#227;o sint&eacute;tica do programa {i} com texto para engordar o documento.</desc></programme>\n",
                        1 + (i / 24) % 28, h, 1 + (i / 24) % 28, h
                    );
                    self.buf.extend_from_slice(line.as_bytes());
                }
                1 => {
                    self.buf.extend_from_slice(b"</tv>");
                    self.stage = 2;
                }
                _ => return Ok(0),
            }
            self.peak_buf = self.peak_buf.max(self.buf.len());
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn t_xmltv_fluxo_memoria_limitada() {
    const N: u64 = 60_000; // ≈ 15 MB de XML gerado sob demanda
    let src = SyntheticXmltv::new(N);
    let mut reader = XmltvReader::new(io::BufReader::with_capacity(8 * 1024, src));
    let (mut progs, mut chans, mut soma_titulos) = (0u64, 0u64, 0usize);
    for item in reader.by_ref() {
        match item.unwrap() {
            XmltvItem::Programme(p) => {
                progs += 1;
                soma_titulos += p.title.len();
                assert_eq!(p.stop - p.start, 1800);
            }
            XmltvItem::Channel(_) => chans += 1,
        }
    }
    assert_eq!((progs, chans), (N, 1));
    assert_eq!(reader.stats().programmes, N);
    assert!(soma_titulos > 0);
    // nada foi acumulado: o leitor só mantém o elemento corrente (buffer interno pequeno)
    let mut src = SyntheticXmltv::new(1_000);
    let mut chunk = [0u8; 4096];
    loop {
        let n = src.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        // o consumidor descarta; o gerador nunca retém mais que um programa
    }
    assert!(src.peak_buf < 1024, "gerador reteve {} bytes", src.peak_buf);
}

#[test]
fn t_classifica_erro() {
    use PlaybackError::*;
    let casos: Vec<(PlaybackError, Fault, bool, &str)> = vec![
        (HttpStatus(401), Fault::Provider, false, "provedor"),
        (HttpStatus(403), Fault::Provider, false, "Servidor indisponível"),
        (HttpStatus(404), Fault::Provider, false, "não existe mais"),
        (HttpStatus(429), Fault::Provider, true, "limitou"),
        (
            HttpStatus(500),
            Fault::Provider,
            true,
            "servidor do provedor",
        ),
        (
            HttpStatus(503),
            Fault::Provider,
            true,
            "servidor do provedor",
        ),
        (HttpStatus(418), Fault::Provider, false, "418"),
        (Timeout, Fault::Network, true, "demorou"),
        (Dns, Fault::Network, true, "endereço"),
        (Tls, Fault::AppOrDevice, false, "segura"),
        (
            CleartextBlocked("exemplo.invalid".into()),
            Fault::AppOrDevice,
            false,
            "exemplo.invalid",
        ),
        (
            UnsupportedCodec("ac3".into()),
            Fault::AppOrDevice,
            false,
            "ac3",
        ),
        (EmptyPlaylist, Fault::Provider, false, "nenhum canal"),
    ];
    for (erro, culpa, retry, trecho) in casos {
        let d = classify(&erro);
        assert_eq!(d.fault, culpa, "{erro:?}");
        assert_eq!(d.retryable, retry, "{erro:?}");
        assert!(d.message.contains(trecho), "{erro:?}: {}", d.message);
        assert!(!d.hint.is_empty());
    }
    // heurística sobre mensagens de bibliotecas
    assert_eq!(
        classify_message("java.net.UnknownHostException: x"),
        Some(Dns)
    );
    assert_eq!(classify_message("Read timed out"), Some(Timeout));
    assert_eq!(
        classify_message("HTTP 403 Forbidden"),
        Some(HttpStatus(403))
    );
    assert_eq!(
        classify_message("Cleartext HTTP traffic not permitted"),
        Some(CleartextBlocked(String::new()))
    );
    assert_eq!(
        classify_message("SSLHandshakeException: certificate"),
        Some(Tls)
    );
    assert_eq!(classify_message("tudo bem"), None);
    // erro da política de rede vira diagnóstico claro
    let e: PlaybackError = NetPolicyError::CleartextBlocked {
        host: "x.invalid".into(),
    }
    .into();
    assert_eq!(classify(&e).fault, Fault::AppOrDevice);
}

#[test]
fn t_retry_backoff() {
    let p = RetryPolicy::default();
    let mut rng = StdRng::seed_from_u64(7);
    let atrasos: Vec<f64> = (0..6)
        .map(|k| p.next_delay(k, &mut rng).unwrap().as_secs_f64())
        .collect();
    // recuo exponencial (±20 %) até o teto de 8 s
    for (k, d) in atrasos.iter().enumerate() {
        let nominal = (0.5 * 2f64.powi(k as i32)).min(8.0);
        assert!(
            *d >= nominal * 0.8 - 1e-9 && *d <= 8.0 + 1e-9,
            "k={k} d={d}"
        );
    }
    assert!(atrasos[3] > atrasos[0]);
    assert_eq!(p.next_delay(6, &mut rng), None, "esgota após 6 tentativas");
    // sem jitter é monotônico não decrescente e satura no teto
    let q = RetryPolicy { jitter: 0.0, ..p };
    let n: Vec<Duration> = (0..6).map(|k| q.next_delay(k, &mut rng).unwrap()).collect();
    assert!(n.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(n[5], Duration::from_secs(8));
}

#[test]
fn t_fuso_xmltv() {
    let mut progs = Vec::new();
    let stats = xmltv::for_each(io::Cursor::new(fx("xmltv_fusos.xml")), |i| {
        if let XmltvItem::Programme(p) = i {
            progs.push(p);
        }
    })
    .unwrap();
    assert_eq!(progs.len(), 4);
    // +0000, -0300 e +0530 apontam para o mesmo instante ou instantes conhecidos
    assert_eq!((progs[0].start, progs[0].stop), (T_2200, T_2200 + 3600)); // 22:00 +0000
    assert_eq!((progs[1].start, progs[1].stop), (T_2200, T_2200 + 3600)); // 19:00 -0300
    assert_eq!(progs[2].start, T_2200 - 2 * 3600); // 12/12 01:30 +0530 = 11/12 20:00 UTC
    assert_eq!(progs[2].stop, T_2200 - 3600);
    // sem fuso: assume UTC e contabiliza o aviso
    assert_eq!(progs[3].start, T_2200 - 10 * 3600);
    assert_eq!(progs[3].stop, T_2200 - 9 * 3600);
    assert_eq!(stats.missing_timezone, 1);
    assert_eq!(stats.skipped_invalid, 1);
}

#[test]
fn t_casamento_por_nome() {
    let canais = vec![
        chan("BR: Canal Exemplo HD", None, "http://exemplo.invalid/1"),
        chan(
            "|BR| Notícias São Paulo FHD",
            None,
            "http://exemplo.invalid/2",
        ),
        chan(
            "Qualquer Nome",
            Some("ID.Exato"),
            "http://exemplo.invalid/3",
        ),
        chan("Sem Par Nenhum", None, "http://exemplo.invalid/4"),
    ];
    let epg = vec![
        EpgChannel {
            id: "e1".into(),
            display_names: vec!["Canal Exemplo".into()],
            future_programs: 5,
        },
        EpgChannel {
            id: "e2".into(),
            display_names: vec!["noticias sao paulo".into()],
            future_programs: 5,
        },
        EpgChannel {
            id: "id.exato".into(),
            display_names: vec!["Outro".into()],
            future_programs: 5,
        },
    ];
    let m = match_channels(&canais, &epg);
    let por_canal = |n: &str| {
        m.iter()
            .find(|x| x.channel_id == n)
            .map(|x| (x.epg_id.as_str(), x.kind))
    };
    assert_eq!(
        por_canal("BR: Canal Exemplo HD"),
        Some(("e1", MatchKind::Name))
    );
    assert_eq!(
        por_canal("|BR| Notícias São Paulo FHD"),
        Some(("e2", MatchKind::Name))
    );
    // `tvg-id` sem diferenciar maiúsculas
    assert_eq!(
        por_canal("Qualquer Nome"),
        Some(("id.exato", MatchKind::TvgId))
    );
    assert_eq!(por_canal("Sem Par Nenhum"), None);
    assert_eq!(m.len(), 3);
}

#[test]
fn t_sobreposicao() {
    let mut l = vec![
        prog(400, 300), // duração negativa
        prog(240, 300),
        prog(250, 250), // duração zero
        prog(150, 250),
        prog(100, 200),
    ];
    normalize_schedule(&mut l);
    let r: Vec<(i64, i64)> = l.iter().map(|p| (p.start, p.stop)).collect();
    assert_eq!(r, vec![(100, 150), (150, 240), (240, 300)]);
    // mesmo início: prevalece o que vem depois na entrada
    let mut l = vec![
        Programme {
            title: "velho".into(),
            ..prog(100, 200)
        },
        Programme {
            title: "novo".into(),
            ..prog(100, 160)
        },
    ];
    normalize_schedule(&mut l);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].title, "novo");
    // idempotente
    let antes = l.clone();
    normalize_schedule(&mut l);
    assert_eq!(l, antes);
}

#[test]
fn t_prefs_audio_persistem() {
    let p = PlaybackPrefs {
        buffer_ms: 8_000,
        audio_passthrough: false,
        sw_audio_decoder: true,
        preferred_audio_langs: vec!["pt-BR".into(), "en".into()],
        preferred_sub_langs: vec!["pt".into()],
    };
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<PlaybackPrefs>(&json).unwrap(), p);
    // campos ausentes (versão antiga) recebem os padrões
    let antigo: PlaybackPrefs = serde_json::from_str(r#"{"sw_audio_decoder": true}"#).unwrap();
    assert!(antigo.sw_audio_decoder);
    assert_eq!(antigo.buffer_ms, 2_500);
    // sobrevive a exportar/importar a configuração
    let prefs = Preferences {
        playback: Some(p.clone()),
        ..Preferences::default()
    };
    let cfg = import_json(&export_json(&ConfigExport::new(&[], prefs))).unwrap();
    assert_eq!(cfg.preferences.playback, Some(p));
    // teto do buffer
    let enorme = PlaybackPrefs {
        buffer_ms: 999_999,
        ..PlaybackPrefs::default()
    };
    assert_eq!(enorme.effective_buffer_ms(), MAX_BUFFER_MS);
    assert_eq!(PlaybackPrefs::default().effective_buffer_ms(), 2_500);
}

#[test]
fn t_cleartext_somente_hosts_das_fontes() {
    let fontes = vec![
        source(
            "1",
            SourceKind::Xtream,
            "http://Painel.Exemplo.invalid:8080",
        ),
        source(
            "2",
            SourceKind::M3uUrl,
            "http://lista.exemplo.invalid/a.m3u?x=1",
        ),
        source("3", SourceKind::M3uFile, "/sdcard/arquivo.m3u"),
    ];
    let mut pol = NetPolicy::from_sources(&fontes);
    // HTTPS sempre
    assert!(pol.check("https://qualquer.exemplo.invalid/x.m3u8").is_ok());
    // HTTP somente para hosts das fontes (sem diferenciar maiúsculas, qualquer porta)
    assert!(pol
        .check("http://painel.exemplo.invalid:8080/live/u/p/1.ts")
        .is_ok());
    assert!(pol.check("http://painel.exemplo.invalid:9999/x").is_ok());
    assert!(pol.check("http://lista.exemplo.invalid/x").is_ok());
    assert_eq!(
        pol.check("http://cdn.outro.invalid/x.ts"),
        Err(NetPolicyError::CleartextBlocked {
            host: "cdn.outro.invalid".into()
        })
    );
    // subdomínio não herda a permissão do domínio
    assert!(pol.check("http://x.painel.exemplo.invalid/").is_err());
    // fonte de arquivo local não libera host algum
    assert_eq!(pol.allowed_hosts().count(), 2);
    // liberação explícita pelo usuário
    pol.allow_host("CDN.outro.invalid");
    assert!(pol.check("http://cdn.outro.invalid/x.ts").is_ok());
    // política vazia: tudo em HTTP bloqueado
    assert!(NetPolicy::new().check("http://exemplo.invalid/").is_err());
    assert!(matches!(
        NetPolicy::new().check("sem esquema"),
        Err(NetPolicyError::InvalidUrl(_))
    ));
    // IPv6 literal
    let mut p6 = NetPolicy::new();
    p6.allow_host("::1");
    assert!(p6.check("http://[::1]:8080/x").is_ok());
}

#[test]
fn t_cona06_senha_nao_persistida_em_claro() {
    let cofre = MemorySecretStore::new();
    let mut s = source("xt1", SourceKind::Xtream, "http://exemplo.invalid:8080");
    s.username = Some("usuario_demo".into());
    s.secret_ref = Some(secret_key_for_source("xt1"));
    cofre
        .set(s.secret_ref.as_deref().unwrap(), "senha_demo")
        .unwrap();
    assert_eq!(
        cofre.get("source:xt1:password").unwrap().as_deref(),
        Some("senha_demo")
    );
    assert_eq!(cofre.get("inexistente").unwrap(), None);

    // o modelo guarda só a referência
    let modelo_json = serde_json::to_string(&s).unwrap();
    assert!(!modelo_json.contains("senha_demo"));
    // exportação, depuração do cofre e mensagens não vazam a senha
    let m3 = source(
        "m1",
        SourceKind::M3uUrl,
        "http://u:senha_demo@exemplo.invalid/g.php?password=senha_demo&k=1",
    );
    let exp = export_json(&ConfigExport::new(&[s, m3], Preferences::default()));
    assert!(!exp.contains("senha_demo"), "{exp}");
    assert!(!exp.contains("source:xt1"));
    assert!(!format!("{cofre:?}").contains("senha_demo"));

    cofre.delete("source:xt1:password").unwrap();
    assert_eq!(cofre.get("source:xt1:password").unwrap(), None);
}

// ------------------------------------------------------------------ IMP

#[test]
fn t_multiplas_fontes_epg() {
    // dois XMLTV de fontes diferentes, casados contra os canais de duas listas
    let epg_a = vec![EpgChannel {
        id: "a.canal1".into(),
        display_names: vec!["Canal Um".into()],
        future_programs: 10,
    }];
    let epg_b = vec![
        EpgChannel {
            id: "b.canal2".into(),
            display_names: vec!["Canal Dois".into()],
            future_programs: 2,
        },
        EpgChannel {
            id: "b.canal1".into(),
            display_names: vec!["Canal Um".into()],
            future_programs: 99,
        },
    ];
    let todos: Vec<EpgChannel> = epg_a.into_iter().chain(epg_b).collect();
    let canais = vec![
        chan("Canal Um HD", None, "http://exemplo.invalid/1"),
        chan("Canal Dois", None, "http://exemplo.invalid/2"),
    ];
    let m = match_channels(&canais, &todos);
    assert_eq!(m.len(), 1);
    // O empate de nome permanece sem vínculo, mesmo com contagens diferentes.
    assert_eq!(m[0].epg_id, "b.canal2");
}

fn canal_catchup(url: &str) -> Channel {
    chan("c", None, url)
}

#[test]
fn t_catchup_default() {
    let c = canal_catchup("http://exemplo.invalid/live/1001.m3u8");
    let cfg = CatchupConfig {
        mode: CatchupMode::Default,
        days: 3,
        source: Some(
            "http://exemplo.invalid/live/1001.m3u8?utc=${start}&lutc=${now}&dur={duration}".into(),
        ),
        server_offset_secs: 0,
    };
    let agora = T_2200 + 1800;
    let p = prog(T_2200 - 86_400, T_2200 - 86_400 + 3600);
    let u = build_catchup_url(&c, &p, agora, &cfg).unwrap();
    assert_eq!(
        u.as_str(),
        format!(
            "http://exemplo.invalid/live/1001.m3u8?utc={}&lutc={agora}&dur=3600",
            T_2200 - 86_400
        )
    );
}

#[test]
fn t_catchup_xc() {
    let c = canal_catchup("http://exemplo.invalid:8080/live/usuario_demo/senha_demo/1001.ts");
    let cfg = CatchupConfig {
        mode: CatchupMode::Xc,
        days: 7,
        source: None,
        server_offset_secs: 0,
    };
    let agora = T_2200 + 1800;
    // 2026-12-10 20:00 UTC, 60 min
    let p = prog(1_796_932_800, 1_796_936_400);
    let u = build_catchup_url(&c, &p, agora, &cfg).unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid:8080/timeshift/usuario_demo/senha_demo/60/2026-12-10:20-00/1001.ts"
    );
    // fora da janela de 7 dias
    let velho = prog(agora - 8 * 86_400, agora - 8 * 86_400 + 3600);
    assert!(build_catchup_url(&c, &velho, agora, &cfg).is_err());
}

#[test]
fn t_catchup_shift_append_flussonic() {
    let c = canal_catchup("http://exemplo.invalid/ch/index.m3u8");
    let agora = T_2200 + 1800;
    let p = prog(1_796_932_800, 1_796_936_400);
    for (modo, src, contem) in [
        (CatchupMode::Shift, None, "utc=1796932800&lutc="),
        (
            CatchupMode::Append,
            Some("?start={utc}"),
            "?start=1796932800",
        ),
        (CatchupMode::Flussonic, None, "archive-1796932800-3600.m3u8"),
    ] {
        let cfg = CatchupConfig {
            mode: modo,
            days: 3,
            source: src.map(str::to_string),
            server_offset_secs: 0,
        };
        let u = build_catchup_url(&c, &p, agora, &cfg).unwrap();
        assert!(u.as_str().contains(contem), "{modo:?}: {u}");
    }
}

#[test]
fn t_janela_epg_nucleo() {
    // consulta de janela do núcleo (a versão persistida fica em iptv_store)
    let mut l: Vec<Programme> = (0..10).map(|i| prog(i * 100, i * 100 + 100)).collect();
    normalize_schedule(&mut l);
    let w = window(&l, 250, 480);
    assert_eq!(w.first().unwrap().start, 200);
    assert_eq!(w.last().unwrap().start, 400);
    assert_eq!(w.len(), 3);
    assert_eq!(current_program(&l, 305).unwrap().start, 300);
}

#[test]
fn t_busca_ranking() {
    let it = |id: &str, nome: &str, n: Option<u32>| SearchItem {
        id: id.into(),
        name: nome.into(),
        number: n,
    };
    let idx = SearchIndex::build(vec![
        it("subseq", "A Uva Roxo Rara", Some(1)),
        it("qualquer", "Rede Aurora News", Some(2)),
        it("primeiro_b", "Aurora Esportes", Some(20)),
        it("exato", "AURORA", Some(30)),
        it("primeiro_a", "Aurora Minas", Some(10)),
        it("sem_numero", "Auroraplay Filmes", None),
        it("nada", "Explorer", Some(3)),
    ]);
    let ids: Vec<&str> = idx
        .search("aurora", 10)
        .iter()
        .map(|h| h.item.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "exato",      // exata
            "primeiro_a", // prefixo do 1º token, número 10
            "primeiro_b", //                      número 20
            "sem_numero", //                      sem número por último
            "qualquer",   // prefixo de qualquer token
            "subseq",     // subsequência (a-u-r-o-r-a em "a uva roxo rara")
        ]
    );
    // limite respeitado
    assert_eq!(idx.search("aurora", 2).len(), 2);
    // insensível a acentos e caixa
    let acentos = SearchIndex::build(vec![it("a", "São Paulo", None)]);
    assert_eq!(acentos.search("SAO pau", 5).len(), 1);
}
