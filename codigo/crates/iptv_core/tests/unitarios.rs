// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes unitários dos algoritmos principais. Dados 100 % sintéticos (`exemplo.invalid`).

use std::io::{Read, Write};
use std::time::Duration;

use iptv_core::catchup::{build_catchup_url, render_template, CatchupError};
use iptv_core::epg::{
    apply_shift, current_program, display_instant, jaccard, match_channels, next_program,
    normalize, normalize_schedule, progress, window, EpgChannel, MatchKind,
};
use iptv_core::m3u::{self, Warning};
use iptv_core::model::{CatchupConfig, CatchupMode, Channel, Programme, StreamOptions};
use iptv_core::retry::RetryPolicy;
use iptv_core::search::{MatchTier, SearchIndex, SearchItem};
use iptv_core::xmltv::{self, parse_xmltv_time, XmltvItem};
use iptv_core::xtream::{
    self, decode_epg_text, AuthResponse, ShortEpg, XtLiveStream, XtSeriesInfo, XtreamAccount,
};
use rand::rngs::StdRng;
use rand::SeedableRng;
use url::Url;

fn fx(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

/// 2026-12-11 22:00:00 UTC.
const T_2200: i64 = 1_797_026_400;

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

// ---------------------------------------------------------------- A1: M3U

#[test]
fn t_a1_bom_crlf_atributos_e_opcoes() {
    let pl = m3u::parse(&fx("bom_crlf.m3u"), None);
    assert!(pl.warnings.is_empty(), "{:?}", pl.warnings);
    assert_eq!(pl.header_attrs["tvg-shift"], "-3");
    assert_eq!(
        pl.epg_urls(),
        vec![
            "http://exemplo.invalid/epg.xml.gz",
            "http://exemplo.invalid/epg2.xml"
        ]
    );
    assert_eq!(pl.entries.len(), 3);

    let e = &pl.entries[0];
    assert_eq!(e.title, "Canal Exemplo HD");
    assert_eq!(e.attrs["tvg-id"], "canal.exemplo.br");
    assert_eq!(e.attrs["tvg-chno"], "10");
    assert_eq!(e.group.as_deref(), Some("Esportes"));
    assert_eq!(e.options.user_agent.as_deref(), Some("ClienteDemo/1.0"));
    assert_eq!(
        e.options.referrer.as_deref(),
        Some("http://exemplo.invalid/")
    );
    assert_eq!(e.props, vec!["inputstream=inputstream.ffmpegdirect"]);
    assert_eq!(
        e.url,
        "http://exemplo.invalid:8080/live/usuario_demo/senha_demo/1001.m3u8"
    );
    assert_eq!(e.duration, -1.0);

    // vírgula no título e aspas no título
    assert_eq!(pl.entries[1].title, "Segundo, Canal \"Especial\"");
    assert_eq!(pl.entries[1].attrs["tvg-name"], "Segundo, Canal");
    // group-title vence #EXTGRP; sem group-title usa #EXTGRP
    assert_eq!(pl.entries[1].group.as_deref(), Some("Filmes"));
    assert_eq!(pl.entries[2].group.as_deref(), Some("Grupo Ext"));
}

#[test]
fn t_a1_heranca_do_cabecalho_nos_canais() {
    let pl = m3u::parse(&fx("bom_crlf.m3u"), None);
    let chs = pl.channels("s1");
    assert_eq!(chs.len(), 3);
    let c0 = &chs[0];
    assert_eq!(c0.number, Some(10));
    assert_eq!(c0.tvg_id.as_deref(), Some("canal.exemplo.br"));
    let cu = c0.catchup.as_ref().unwrap();
    assert_eq!(cu.mode, CatchupMode::Default);
    assert_eq!(cu.days, 3);
    assert!(cu.source.as_deref().unwrap().contains("{utc}"));
    // herda `catchup="shift"` e `tvg-shift` do cabeçalho
    assert_eq!(chs[1].catchup.as_ref().unwrap().mode, CatchupMode::Shift);
    assert_eq!(chs[1].tvg_shift, Some(-3.0));
    // ids estáveis e distintos
    assert_ne!(chs[0].id, chs[1].id);
    assert_eq!(chs[0].id, pl.channels("s1")[0].id);
    // opções por item chegam ao canal
    assert_eq!(c0.options.user_agent.as_deref(), Some("ClienteDemo/1.0"));
}

#[test]
fn t_a1_latin1_com_aviso() {
    let pl = m3u::parse(&fx("latin1.m3u"), None);
    assert_eq!(pl.warnings, vec![Warning::Encoding]);
    assert_eq!(pl.entries[0].title, "São Paulo – Notícias");
    assert_eq!(pl.entries[0].group.as_deref(), Some("Notícias"));
}

#[test]
fn t_a1_atributos_sem_aspas_e_aspas_simples() {
    let pl = m3u::parse(&fx("unquoted.m3u"), None);
    assert!(pl.warnings.is_empty());
    let a = &pl.entries[0];
    assert_eq!(a.attrs["tvg-id"], "canal.a");
    assert_eq!(a.attrs["tvg-name"], "Canal_A");
    assert_eq!(a.attrs["tvg-chno"], "7");
    assert_eq!(a.group.as_deref(), Some("Esportes"));
    assert_eq!(a.title, "Canal A");
    let b = &pl.entries[1];
    assert_eq!(b.attrs["tvg-id"], "canal.b");
    assert_eq!(b.group.as_deref(), Some("Filmes e Series"));
}

#[test]
fn t_a1_orfaos_e_url_relativa() {
    let base = Url::parse("http://exemplo.invalid/listas/lista.m3u").unwrap();
    let pl = m3u::parse(&fx("orphans.m3u"), Some(&base));
    assert_eq!(pl.entries.len(), 1);
    assert_eq!(pl.entries[0].title, "Relativo");
    assert_eq!(
        pl.entries[0].url,
        "http://exemplo.invalid/listas/streams/rel.ts"
    );
    assert_eq!(
        pl.warnings,
        vec![Warning::OrphanExtinf(2), Warning::OrphanExtinf(5)]
    );
    // sem base, a URL relativa é mantida
    let pl = m3u::parse(&fx("orphans.m3u"), None);
    assert_eq!(pl.entries[0].url, "streams/rel.ts");
}

#[test]
fn t_a1_sem_cabecalho_cr_antigo_e_url_solta() {
    let pl = m3u::parse(
        b"#EXTINF:-1,A\rhttp://exemplo.invalid/a\rhttp://exemplo.invalid/b\r",
        None,
    );
    assert_eq!(pl.warnings, vec![Warning::MissingHeader]);
    assert_eq!(pl.entries.len(), 2);
    assert_eq!(pl.entries[0].title, "A");
    assert_eq!(pl.entries[1].url, "http://exemplo.invalid/b");
}

#[test]
fn t_a1_arquivo_vazio() {
    let pl = m3u::parse(b"", None);
    assert!(pl.entries.is_empty());
    let pl = m3u::parse(b"#EXTM3U\n", None);
    assert!(pl.entries.is_empty() && pl.warnings.is_empty());
}

// ---------------------------------------------------------------- A2: Xtream

#[test]
fn t_a2_tipos_mistos() {
    let list: Vec<XtLiveStream> = serde_json::from_slice(&fx("xtream_live_mixed.json")).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].stream_id, Some(1001));
    assert_eq!(list[0].tv_archive, Some(true));
    assert_eq!(list[0].tv_archive_duration, Some(7));
    assert_eq!(list[0].direct_source, None);
    assert_eq!(list[1].num, Some(2));
    assert_eq!(list[1].stream_id, Some(1002));
    assert_eq!(list[1].stream_icon, None);
    assert_eq!(list[1].epg_channel_id, None);
    assert_eq!(list[1].category_id.as_deref(), Some("12"));
    assert_eq!(list[1].tv_archive, Some(false));
    assert_eq!(list[1].tv_archive_duration, None);
    assert_eq!(list[2].num, Some(3));
    assert_eq!(list[2].stream_id, None);
    assert_eq!(list[2].tv_archive, Some(true));

    let acc = XtreamAccount {
        base: "http://exemplo.invalid:8080/",
        username: "usuario_demo",
        password: "senha_demo",
    };
    let c0 = list[0].to_channel("s1", &acc).unwrap();
    assert_eq!(
        c0.url,
        "http://exemplo.invalid:8080/live/usuario_demo/senha_demo/1001.ts"
    );
    assert_eq!(c0.catchup.as_ref().unwrap().mode, CatchupMode::Xc);
    assert_eq!(c0.catchup.as_ref().unwrap().days, 7);
    assert_eq!(c0.tvg_id.as_deref(), Some("canal.exemplo.br"));
    let c1 = list[1].to_channel("s1", &acc).unwrap();
    assert_eq!(c1.url, "http://exemplo.invalid/direto/1002.ts");
    assert!(c1.catchup.is_none());
    assert!(list[2].to_channel("s1", &acc).is_none());
}

#[test]
fn t_a2_autenticacao() {
    let a: AuthResponse = serde_json::from_slice(&fx("xtream_auth.json")).unwrap();
    assert!(a.is_authenticated());
    assert_eq!(a.user_info.exp_date, Some(1_893_456_000));
    assert_eq!(a.user_info.is_trial, Some(false));
    assert_eq!(a.user_info.max_connections, Some(1));
    assert_eq!(a.user_info.allowed_output_formats, vec!["m3u8", "ts"]);
    let s = a.server_info.unwrap();
    assert_eq!(s.port, Some(8080));
    assert_eq!(s.timezone.as_deref(), Some("America/Sao_Paulo"));
    let f: AuthResponse = serde_json::from_slice(&fx("xtream_auth_falha.json")).unwrap();
    assert!(!f.is_authenticated());
}

#[test]
fn t_a2_urls_por_tabela() {
    let base = "http://exemplo.invalid:8080";
    let casos: Vec<(String, &str)> = vec![
        (
            xtream::live_url(base, "u", "p", 1001, "ts"),
            "http://exemplo.invalid:8080/live/u/p/1001.ts",
        ),
        (
            xtream::live_url("http://exemplo.invalid:8080/", "u", "p", 1001, ".m3u8"),
            "http://exemplo.invalid:8080/live/u/p/1001.m3u8",
        ),
        (
            xtream::live_url(base, "u", "p", 1, ""),
            "http://exemplo.invalid:8080/live/u/p/1.ts",
        ),
        (
            xtream::movie_url(base, "u", "p", 2001, "mkv"),
            "http://exemplo.invalid:8080/movie/u/p/2001.mkv",
        ),
        (
            xtream::movie_url(base, "u", "p", 2001, ""),
            "http://exemplo.invalid:8080/movie/u/p/2001.mp4",
        ),
        (
            xtream::series_url(base, "u", "p", "5001", "mkv"),
            "http://exemplo.invalid:8080/series/u/p/5001.mkv",
        ),
        (
            xtream::live_url(base, "u s", "p/x", 7, "ts"),
            "http://exemplo.invalid:8080/live/u%20s/p%2Fx/7.ts",
        ),
    ];
    for (obtido, esperado) in casos {
        assert_eq!(obtido, esperado);
    }
    let acc = XtreamAccount {
        base,
        username: "u",
        password: "p",
    };
    // 2026-12-10 20:00 UTC
    assert_eq!(
        xtream::timeshift_url(&acc, 60, 1_796_932_800, 0, "1001", "ts"),
        "http://exemplo.invalid:8080/timeshift/u/p/60/2026-12-10:20-00/1001.ts"
    );
    // servidor em UTC-3
    assert_eq!(
        xtream::timeshift_url(&acc, 90, 1_796_932_800, -3 * 3600, "1001", "m3u8"),
        "http://exemplo.invalid:8080/timeshift/u/p/90/2026-12-10:17-00/1001.m3u8"
    );
}

#[test]
fn t_a2_series_info_e_episodios() {
    let si: XtSeriesInfo = serde_json::from_slice(&fx("xtream_series_info.json")).unwrap();
    let info = si.info.as_ref().unwrap();
    assert_eq!(info.rating, Some(7.5));
    assert_eq!(info.backdrop_path, vec!["http://exemplo.invalid/b.jpg"]);
    let acc = XtreamAccount {
        base: "http://exemplo.invalid:8080",
        username: "u",
        password: "p",
    };
    let eps = si.to_episodes("30", &acc);
    assert_eq!(eps.len(), 2);
    assert_eq!(
        eps[0].url,
        "http://exemplo.invalid:8080/series/u/p/5001.mkv"
    );
    assert_eq!(eps[0].duration_secs, Some(2700));
    assert_eq!((eps[1].season, eps[1].number), (1, 2));
    assert_eq!(eps[1].duration_secs, None); // `info: []` tolerado

    let vazia: XtSeriesInfo = serde_json::from_slice(&fx("xtream_series_info_vazia.json")).unwrap();
    assert!(vazia.episodes.is_empty());
}

#[test]
fn t_a2_short_epg_base64() {
    let e: ShortEpg = serde_json::from_slice(&fx("xtream_short_epg.json")).unwrap();
    assert_eq!(e.epg_listings[0].title.as_deref(), Some("Programa Exemplo"));
    assert_eq!(
        e.epg_listings[0].description.as_deref(),
        Some("Descrição fictícia")
    );
    assert_eq!(e.epg_listings[1].title.as_deref(), Some("Texto Simples"));
    assert_eq!(e.epg_listings[1].description, None);
    let ps = e.to_programmes("canal.exemplo.br");
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[0].start, 1_765_490_400);
    assert_eq!(ps[1].stop, 1_765_497_600);
}

#[test]
fn t_a2_texto_simples_nao_e_decodificado() {
    for t in [
        "Noticias",
        "Esportes",
        "Filme",
        "jornal local",
        "ABCD",
        "",
    ] {
        assert_eq!(decode_epg_text(t), t, "{t:?}");
    }
}

// ---------------------------------------------------------------- A3: XMLTV

fn collect(xml: &[u8]) -> (Vec<XmltvItem>, xmltv::XmltvStats) {
    let mut items = Vec::new();
    let stats = xmltv::for_each(std::io::Cursor::new(xml.to_vec()), |i| items.push(i)).unwrap();
    (items, stats)
}

#[test]
fn t_a3_datas_por_tabela() {
    let casos = [
        ("20261211220000 +0000", Some((T_2200, true))),
        ("20261211190000 -0300", Some((T_2200, true))),
        ("20261212033000 +0530", Some((T_2200, true))),
        ("202612112200 +0000", Some((T_2200, true))),
        ("20261211220000", Some((T_2200, false))),
        ("20261211220000Z", Some((T_2200, true))),
        ("20261211190000 -03:00", Some((T_2200, true))),
        ("20261211", Some((T_2200 - 22 * 3600, false))),
        ("20261311220000", None),
        ("2026121122", Some((T_2200, false))),
        ("lixo", None),
        ("20261211220000 +9999", None),
    ];
    for (s, esperado) in casos {
        assert_eq!(parse_xmltv_time(s), esperado, "{s}");
    }
}

#[test]
fn t_a3_canais_entidades_e_contadores() {
    let (items, stats) = collect(&fx("xmltv_fusos.xml"));
    assert_eq!(stats.channels, 2);
    assert_eq!(stats.programmes, 4);
    assert_eq!(stats.skipped_invalid, 1);
    assert_eq!(stats.missing_timezone, 1);
    let XmltvItem::Channel(c) = &items[0] else {
        panic!()
    };
    assert_eq!(c.id, "canal.exemplo.br");
    assert_eq!(c.display_names, vec!["Canal Exemplo HD", "Canal Exemplo"]);
    assert_eq!(
        c.icon.as_deref(),
        Some("http://exemplo.invalid/logos/c1.png")
    );
    let XmltvItem::Channel(c2) = &items[1] else {
        panic!()
    };
    assert_eq!(c2.display_names, vec!["Outro & Cia"]);
    let XmltvItem::Programme(p) = &items[2] else {
        panic!()
    };
    assert_eq!(p.title, "Jornal & Cia");
    assert!(p.desc.as_deref().unwrap().starts_with("Descrição é"));
    assert_eq!(p.category.as_deref(), Some("Noticias"));
}

#[test]
fn t_a3_gzip_equivale_ao_texto() {
    let xml = fx("xmltv_fusos.xml");
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(&xml).unwrap();
    let gz = enc.finish().unwrap();
    assert_eq!(&gz[..2], &[0x1f, 0x8b]);
    let (plain, _) = collect(&xml);
    let (zipped, stats) = collect(&gz);
    assert_eq!(plain, zipped);
    assert_eq!(stats.programmes, 4);
}

#[test]
fn t_a3_xml_malformado_retorna_erro() {
    let r = xmltv::for_each(
        std::io::Cursor::new(b"<tv><programme start=\"20261211220000\" stop=\"x\" channel=\"c\"><title>A</tit></programme></tv>".to_vec()),
        |_| {},
    );
    assert!(r.is_err());
}

#[test]
fn t_a3_maybe_gzip_nao_consome_entrada_comum() {
    let mut r = xmltv::maybe_gzip(std::io::Cursor::new(b"<tv/>".to_vec())).unwrap();
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    assert_eq!(s, "<tv/>");
}

// ---------------------------------------------------------------- A4: EPG

#[test]
fn t_a4_normalize_tabela() {
    let casos = [
        ("BR: Aurora HD", "aurora"),
        ("|BR| São Paulo FHD +1", "sao paulo"),
        ("[PT] Canal   4K UHD", "canal"),
        ("Canal  Exemplo -- H265", "canal exemplo"),
        ("Toon Planet SD", "toon planet"),
        ("ZETA 2", "zeta 2"),
        ("Açaí+Café", "acai cafe"),
        ("HD", ""),
    ];
    for (entrada, esperado) in casos {
        assert_eq!(normalize(entrada), esperado, "{entrada}");
        assert_eq!(normalize(&normalize(entrada)), normalize(entrada));
    }
}

#[test]
fn t_a4_prioridade_tvg_id_sobre_nome() {
    let canais = vec![chan(
        "Aurora HD",
        Some("outro.id"),
        "http://exemplo.invalid/1",
    )];
    let epg = vec![
        EpgChannel {
            id: "aurora".into(),
            display_names: vec!["Aurora".into()],
            future_programs: 10,
        },
        EpgChannel {
            id: "outro.id".into(),
            display_names: vec!["Qualquer".into()],
            future_programs: 1,
        },
    ];
    let m = match_channels(&canais, &epg);
    assert_eq!(m.len(), 1);
    assert_eq!(
        (m[0].epg_id.as_str(), m[0].kind),
        ("outro.id", MatchKind::TvgId)
    );
}

#[test]
fn t_a4_casamento_aproximado_e_limiar() {
    let canais = vec![
        chan(
            "Canal Exemplo Esportes Premium",
            None,
            "http://exemplo.invalid/1",
        ),
        chan("Totalmente Diferente", None, "http://exemplo.invalid/2"),
    ];
    let epg = vec![EpgChannel {
        id: "x1".into(),
        display_names: vec!["Canal Exemplo Esporte Premium".into()],
        future_programs: 0,
    }];
    assert!(
        jaccard(
            "canal exemplo esportes premium",
            "canal exemplo esporte premium"
        ) >= 0.8
    );
    let m = match_channels(&canais, &epg);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].kind, MatchKind::Fuzzy);
    assert_eq!(m[0].channel_id, "Canal Exemplo Esportes Premium");
}

#[test]
fn t_a4_nome_exato_precede_nome_sem_sufixo() {
    let canais = vec![chan("Canal Exemplo", None, "http://exemplo.invalid/1")];
    let epg = vec![
        EpgChannel {
            id: "a".into(),
            display_names: vec!["Canal Exemplo".into()],
            future_programs: 3,
        },
        EpgChannel {
            id: "b".into(),
            display_names: vec!["Canal Exemplo HD".into()],
            future_programs: 40,
        },
    ];
    let m = match_channels(&canais, &epg);
    assert_eq!(m[0].epg_id, "a");
    assert_eq!(m[0].kind, MatchKind::Name);
}

#[test]
fn t_a4_programa_corrente_progresso_e_janela() {
    let mut l = vec![prog(100, 200), prog(200, 300), prog(400, 500)];
    normalize_schedule(&mut l);
    assert_eq!(current_program(&l, 99), None);
    assert_eq!(current_program(&l, 100).unwrap().start, 100);
    assert_eq!(current_program(&l, 199).unwrap().start, 100);
    assert_eq!(current_program(&l, 200).unwrap().start, 200);
    assert_eq!(current_program(&l, 350), None, "lacuna entre programas");
    assert_eq!(current_program(&l, 500), None);
    assert_eq!(next_program(&l, 350).unwrap().start, 400);
    assert_eq!(next_program(&l, 450), None);
    let p = &l[0];
    assert_eq!(progress(p, 100), 0.0);
    assert!((progress(p, 125) - 0.25).abs() < 1e-12);
    assert_eq!(progress(p, 999), 1.0);
    assert_eq!(progress(p, -5), 0.0);
    assert_eq!(window(&l, 150, 420).len(), 3);
    assert_eq!(window(&l, 300, 400).len(), 0);
    assert_eq!(window(&l, 200, 201).len(), 1);
}

#[test]
fn t_a4_tvg_shift_e_fuso_no_instante() {
    let mut l = vec![prog(1000, 4600)];
    apply_shift(&mut l, 1.0, -0.5);
    assert_eq!((l[0].start, l[0].stop), (1000 + 1800, 4600 + 1800));
    // fuso com horário de verão: -3h antes de `corte`, -2h depois
    let corte = 10_000;
    let tz = |t: i64| if t < corte { -3 * 3600 } else { -2 * 3600 };
    assert_eq!(display_instant(corte - 1, 0.0, 0.0, tz), corte - 1 - 10_800);
    assert_eq!(display_instant(corte, 0.0, 0.0, tz), corte - 7_200);
    assert_eq!(display_instant(corte, 1.0, 0.5, tz), corte + 5_400 - 7_200);
}

// ---------------------------------------------------------------- A5: catch-up

fn cfg(mode: CatchupMode, days: u32, source: Option<&str>) -> CatchupConfig {
    CatchupConfig {
        mode,
        days,
        source: source.map(str::to_string),
        server_offset_secs: 0,
    }
}

/// Programa de 60 min começando 2026-12-10 20:00 UTC.
fn p_ontem() -> Programme {
    prog(1_796_932_800, 1_796_932_800 + 3600)
}

const AGORA: i64 = T_2200 + 1800;

#[test]
fn t_a5_append_e_shift() {
    let c = chan("c", None, "http://exemplo.invalid/live/1001.m3u8");
    let u = build_catchup_url(
        &c,
        &p_ontem(),
        AGORA,
        &cfg(CatchupMode::Append, 3, Some("?utc={utc}&lutc={lutc}")),
    )
    .unwrap();
    assert_eq!(
        u.as_str(),
        format!("http://exemplo.invalid/live/1001.m3u8?utc=1796932800&lutc={AGORA}")
    );
    let c2 = chan("c", None, "http://exemplo.invalid/live/1001.m3u8?token=abc");
    let u = build_catchup_url(
        &c2,
        &p_ontem(),
        AGORA,
        &cfg(CatchupMode::Append, 3, Some("?utc={utc}")),
    )
    .unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid/live/1001.m3u8?token=abc&utc=1796932800"
    );
    let u = build_catchup_url(&c, &p_ontem(), AGORA, &cfg(CatchupMode::Shift, 3, None)).unwrap();
    assert_eq!(
        u.as_str(),
        format!("http://exemplo.invalid/live/1001.m3u8?utc=1796932800&lutc={AGORA}")
    );
    let u = build_catchup_url(&c2, &p_ontem(), AGORA, &cfg(CatchupMode::Shift, 3, None)).unwrap();
    assert!(u
        .as_str()
        .starts_with("http://exemplo.invalid/live/1001.m3u8?token=abc&utc=1796932800&lutc="));
    assert_eq!(
        build_catchup_url(&c, &p_ontem(), AGORA, &cfg(CatchupMode::Append, 3, None)),
        Err(CatchupError::MissingSource)
    );
}

#[test]
fn t_a5_flussonic() {
    let c = chan("c", None, "http://exemplo.invalid:8080/canal1/index.m3u8");
    let u =
        build_catchup_url(&c, &p_ontem(), AGORA, &cfg(CatchupMode::Flussonic, 3, None)).unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid:8080/canal1/archive-1796932800-3600.m3u8"
    );
    let c = chan("c", None, "http://exemplo.invalid/canal2.m3u8");
    let u =
        build_catchup_url(&c, &p_ontem(), AGORA, &cfg(CatchupMode::Flussonic, 3, None)).unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid/canal2/archive-1796932800-3600.m3u8"
    );
}

#[test]
fn t_a5_janela_e_estados_de_erro() {
    let c = chan("c", None, "http://exemplo.invalid/live/1.m3u8");
    let velho = prog(AGORA - 4 * 86_400, AGORA - 4 * 86_400 + 3600);
    assert_eq!(
        build_catchup_url(&c, &velho, AGORA, &cfg(CatchupMode::Shift, 3, None)),
        Err(CatchupError::OutOfWindow {
            age_secs: 4 * 86_400,
            window_secs: 3 * 86_400
        })
    );
    // exatamente no limite ainda vale
    let limite = prog(AGORA - 3 * 86_400, AGORA - 3 * 86_400 + 3600);
    assert!(build_catchup_url(&c, &limite, AGORA, &cfg(CatchupMode::Shift, 3, None)).is_ok());
    assert_eq!(
        build_catchup_url(&c, &p_ontem(), AGORA, &cfg(CatchupMode::Shift, 0, None)),
        Err(CatchupError::Disabled)
    );
    let futuro = prog(AGORA + 60, AGORA + 3600);
    assert_eq!(
        build_catchup_url(&c, &futuro, AGORA, &cfg(CatchupMode::Shift, 3, None)),
        Err(CatchupError::NotYetAired)
    );
}

#[test]
fn t_a5_default_com_modelo_absoluto_e_relativo() {
    let c = chan("c", None, "http://exemplo.invalid/live/1.m3u8");
    let abs = "http://exemplo.invalid/arq/${start}-${end}-{duration}.ts";
    let u = build_catchup_url(
        &c,
        &p_ontem(),
        AGORA,
        &cfg(CatchupMode::Default, 3, Some(abs)),
    )
    .unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid/arq/1796932800-1796936400-3600.ts"
    );
    // sem URL absoluta comporta-se como append
    let u = build_catchup_url(
        &c,
        &p_ontem(),
        AGORA,
        &cfg(
            CatchupMode::Default,
            3,
            Some("?cutv={Y}-{m}-{d}T{H}:{M}:{S}"),
        ),
    )
    .unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid/live/1.m3u8?cutv=2026-12-10T20:00:00"
    );
}

#[test]
fn t_a5_template_marcadores() {
    let (s, e, n) = (1_796_932_800, 1_796_936_400, 1_797_028_200);
    assert_eq!(
        render_template("{utc}/{utcend}/{lutc}", s, e, n),
        format!("{s}/{e}/{n}")
    );
    assert_eq!(
        render_template("${start}${end}${now}${timestamp}", s, e, n),
        format!("{s}{e}{n}{n}")
    );
    assert_eq!(render_template("{duration:60}", s, e, n), "60");
    assert_eq!(render_template("{offset:3600}", s, e, n), "26"); // (n-s)=95400 s → 26,5 h
    assert_eq!(
        render_template("{Y}{m}{d}{H}{M}{S}", s, e, n),
        "20261210200000"
    );
    assert_eq!(
        render_template("{utc:Y-m-d H:M}", s, e, n),
        "2026-12-10 20:00"
    );
    assert_eq!(
        render_template("{catchup-id}${x}{aberto", s, e, n),
        "{catchup-id}${x}{aberto"
    );
    assert_eq!(render_template("preço $5", s, e, n), "preço $5");
}

#[test]
fn t_a5_xc_fuso_do_servidor_e_url_incompativel() {
    let c = chan(
        "c",
        None,
        "http://exemplo.invalid:8080/live/usuario_demo/senha_demo/1001.m3u8",
    );
    let mut cf = cfg(CatchupMode::Xc, 7, None);
    cf.server_offset_secs = -3 * 3600;
    let u = build_catchup_url(&c, &p_ontem(), AGORA, &cf).unwrap();
    assert_eq!(
        u.as_str(),
        "http://exemplo.invalid:8080/timeshift/usuario_demo/senha_demo/60/2026-12-10:17-00/1001.m3u8"
    );
    // duração arredondada para cima em minutos
    let p = prog(1_796_932_800, 1_796_932_800 + 3601);
    let u = build_catchup_url(&c, &p, AGORA, &cfg(CatchupMode::Xc, 7, None)).unwrap();
    assert!(u.path().contains("/61/"));
    let ruim = chan("c", None, "http://exemplo.invalid/1.ts");
    assert!(matches!(
        build_catchup_url(&ruim, &p_ontem(), AGORA, &cfg(CatchupMode::Xc, 7, None)),
        Err(CatchupError::UnsupportedUrl(_))
    ));
}

// ---------------------------------------------------------------- A6: busca

fn item(id: &str, name: &str, n: Option<u32>) -> SearchItem {
    SearchItem {
        id: id.into(),
        name: name.into(),
        number: n,
    }
}

#[test]
fn t_a6_acentos_limite_e_vazio() {
    let idx = SearchIndex::build(vec![
        item("1", "Notícias 24h", None),
        item("2", "Canal Noticias", None),
        item("3", "Esportes", None),
    ]);
    assert_eq!(idx.len(), 3);
    let r = idx.search("NOTICIAS", 10);
    assert_eq!(
        r.iter().map(|h| h.item.id.as_str()).collect::<Vec<_>>(),
        vec!["1", "2"]
    );
    assert_eq!(idx.search("noticias", 1).len(), 1);
    assert!(idx.search("   ", 10).is_empty());
    assert!(idx.search("zzzz", 10).is_empty());
    assert!(idx.search("noticias", 0).is_empty());
}

#[test]
fn t_a6_multiplos_termos_e_subsequencia() {
    let idx = SearchIndex::build(vec![
        item("1", "Cinema Network", None),
        item("2", "Network Cinema Kids", None),
        item("3", "Explorer Channel", None),
    ]);
    let r = idx.search("cin net", 10);
    assert_eq!(r[0].item.id, "1");
    assert_eq!(r[0].tier, MatchTier::PrefixFirstToken);
    assert_eq!(r[1].tier, MatchTier::PrefixAnyToken);
    let r = idx.search("xplrr", 10);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].tier, MatchTier::Subsequence);
}

// ---------------------------------------------------------------- A7: retry

#[test]
fn t_a7_atrasos_nominais_e_esgotamento() {
    let p = RetryPolicy::default();
    let ms: Vec<u128> = (0..6)
        .map(|k| p.nominal_delay(k).unwrap().as_millis())
        .collect();
    assert_eq!(ms, vec![500, 1000, 2000, 4000, 8000, 8000]);
    assert_eq!(p.nominal_delay(6), None);
    let mut rng = StdRng::seed_from_u64(1);
    assert_eq!(p.next_delay(6, &mut rng), None);
    assert!(p.next_delay(5, &mut rng).is_some());
}

#[test]
fn t_a7_jitter_dentro_da_faixa_e_deterministico() {
    let p = RetryPolicy::default();
    let seq = |seed| {
        let mut rng = StdRng::seed_from_u64(seed);
        (0..6)
            .map(|k| p.next_delay(k, &mut rng).unwrap())
            .collect::<Vec<Duration>>()
    };
    assert_eq!(seq(42), seq(42));
    assert_ne!(seq(42), seq(43));
    for seed in 0..200 {
        for (k, d) in seq(seed).into_iter().enumerate() {
            let nominal = p.nominal_delay(k as u32).unwrap().as_secs_f64();
            let s = d.as_secs_f64();
            assert!(
                s >= nominal * 0.8 - 1e-9 && s <= p.max.as_secs_f64() + 1e-9,
                "k={k} s={s}"
            );
            assert!(s <= nominal * 1.2 + 1e-9);
        }
    }
}
