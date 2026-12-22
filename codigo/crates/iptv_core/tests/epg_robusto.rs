// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes e benchmarks de EPG robusto v2: casamento, falsos positivos, timeshift,
//! classificação conservadora por tema/modalidade e agrupamento da lista de desejos.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iptv_core::epg::{
    clamp_epg_offset_minutes, conservative_similarity, extract_timeshift_secs, match_channels,
    match_channels_with_overrides, normalize, normalize_tvg_id, search_epg_channels, EpgChannel,
    EpgIndex, MatchKind, MatchRule,
};
use iptv_core::epg_topics::{
    classify_programme, find_wishlist_matches, SportModality, Topic,
};
use iptv_core::m3u::{panel_key, xtream_ref_url};
use iptv_core::model::{Channel, Programme, StreamOptions};

fn chan(id: &str, name: &str, tvg_id: Option<&str>, tvg_name: Option<&str>) -> Channel {
    Channel {
        id: id.to_string(),
        source_id: "s1".to_string(),
        name: name.to_string(),
        number: Some(1),
        logo: None,
        group: None,
        category_id: None,
        tvg_id: tvg_id.map(str::to_string),
        tvg_name: tvg_name.map(str::to_string),
        tvg_shift: None,
        url: format!("http://exemplo.invalid/live/{id}.ts"),
        catchup: None,
        options: StreamOptions::default(),
    }
}

fn epg_ch(id: &str, names: &[&str], future: usize) -> EpgChannel {
    EpgChannel {
        id: id.to_string(),
        display_names: names.iter().map(|s| s.to_string()).collect(),
        future_programs: future,
    }
}

#[test]
fn identificador_xtream_precede_nome_mas_nao_tvg_id() {
    let mut indice = EpgIndex::new(&[epg_ch("123", &["Outro"], 1), epg_ch("tvg", &["Nome"], 1)]);
    indice.set_panel(panel_key("https://exemplo.invalid:8080/xmltv.php?username=u&password=p"));
    let mut canal = chan("c", "Nome", None, None);
    canal.url = "https://exemplo.invalid:8080/live/u/p/123.ts".to_string();
    let vinculo = indice.match_one(&canal, &HashMap::new()).unwrap();
    assert_eq!((vinculo.epg_id.as_str(), vinculo.rule), ("123", MatchRule::XtreamStreamId));
    canal.tvg_id = Some("tvg".to_string());
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "tvg");
    canal.tvg_id = None;
    canal.url = "https://exemplo.invalid/movie/u/p/123.ts".to_string();
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "tvg");
}

#[test]
fn nome_limpo_descarta_marcadores_e_recusa_duplicatas() {
    for name in ["001 - Aurora FHD", "Aurora HD", "Aurora SD", "Aurora 4K", "Aurora H265", "Aurora H.265", "Aurora ²", "Aurora [L]", "Aurora LEG", "Aurora TV"] {
        assert_eq!(normalize(name), "aurora", "{name}");
    }
    let indice = EpgIndex::new(&[epg_ch("um", &["Aurora"], 9), epg_ch("dois", &["Aurora"], 1)]);
    assert!(indice.match_one(&chan("c", "Aurora HD", None, None), &HashMap::new()).is_none());
    let paises = EpgIndex::new(&[epg_ch("aurora.br", &["Aurora"], 1), epg_ch("aurora.us", &["Aurora"], 1)]);
    let mut brasileiro = chan("c", "Aurora FHD", None, None);
    brasileiro.group = Some("BR | Abertos".into());
    assert_eq!(paises.match_one(&brasileiro, &HashMap::new()).unwrap().epg_id, "aurora.br");
}

#[test]
fn normalizacao_cobre_prefixos_sufixos_ufs_e_preserva_nomes() {
    let casos = [
        ("BR | Aurora FHD", "aurora"),
        ("BR: Aurora HD", "aurora"),
        ("[BR] Aurora (Alt)", "aurora"),
        ("|BR| São Paulo FHD +1", "sao paulo"),
        ("ESPORTES | Quadra 2 4K", "quadra 2"),
        ("001 - BR | Faixa HD H265", "faixa"),
        ("012. VEGA [FHD]", "vega"),
        ("CH 50 - Orion TV H.265", "orion"),
        ("#07 [PT] RTP 1 HEVC", "rtp 1"),
        ("US - ARENA 2 (Backup)", "arena 2"),
        ("Cineteca Premium 1080p 60fps", "cineteca premium"),
        ("Explorer Turbo Ultra HD", "explorer turbo"),
        ("ZETA 2", "zeta 2"),
        ("24 Horas", "24 horas"),
        // Auditoria #4: UFs brasileiras e nomes compostos com `|` / `[...]` não se perdem
        ("SP - Aurora", "sp aurora"),
        ("RJ - Orion TV HD", "rj orion"),
        ("MG - VEGA Montanhas", "mg vega montanhas"),
        ("(RJ) Aurora", "rj aurora"),
        ("(SP) Faixa", "sp faixa"),
        ("BR | ARENA | 2", "arena 2"),
        ("[ZETA 2] ZETA", "zeta 2 zeta"),
    ];
    for (raw, expected) in casos {
        assert_eq!(normalize(raw), expected, "entrada: {raw}");
        assert_eq!(normalize(&normalize(raw)), expected, "idempotência: {raw}");
    }
}

#[test]
fn regras_em_ordem_e_registro_da_regra_casada() {
    let epg = vec![
        epg_ch("Aurora.BR", &["Aurora"], 10),
        epg_ch("vega.hd.br", &["VEGA"], 10),
        epg_ch("faixa_exato", &["Faixa HD"], 10),
        epg_ch("faixa_limpo", &["Faixa"], 10),
        epg_ch("record_sp", &["Record Sao Paulo"], 10),
        epg_ch("esporte_fuzzy", &["Canal Exemplo Esporte Premium"], 10),
        epg_ch("manual_target", &["Alvo Manual"], 5),
    ];

    let canais = vec![
        // 0: manual tem prioridade sobre tudo
        chan("c_manual", "Aurora HD", Some("Aurora.BR"), None),
        // 1: tvg-id exato
        chan("c_id_exact", "Qualquer Coisa", Some("Aurora.BR"), None),
        // 2: tvg-id normalizado (case + pontuação + sufixo HD no tvg-id)
        chan("c_id_norm", "Outro Nome", Some("VEGA.BR"), None),
        // 3: nome normalizado exato (prefere "Faixa HD" antes de "Faixa" sem sufixo)
        chan("c_name_exact", "Faixa HD", None, None),
        // 4: nome normalizado sem prefixos/sufixos ("BR | Faixa FHD (Alt)" -> "faixa")
        chan("c_name_stripped", "BR | Faixa FHD (Alt)", None, None),
        // 5: nome sem acento/prefixo/número -> "record sao paulo"
        chan("c_name_stripped2", "015 - [BR] Record São Paulo H265", None, None),
        // 6: fuzzy conservador (singular/plural)
        chan("c_fuzzy", "Canal Exemplo Esportes Premium", None, None),
    ];

    let mut overrides = HashMap::new();
    overrides.insert("c_manual".to_string(), "manual_target".to_string());

    let res = match_channels_with_overrides(&canais, &epg, &overrides);
    let by_ch: HashMap<_, _> = res
        .iter()
        .map(|m| (m.channel_id.as_str(), (m.epg_id.as_str(), m.kind, m.rule)))
        .collect();

    assert_eq!(
        by_ch["c_manual"],
        ("manual_target", MatchKind::TvgId, MatchRule::Manual)
    );
    assert_eq!(
        by_ch["c_id_exact"],
        ("Aurora.BR", MatchKind::TvgId, MatchRule::TvgIdExact)
    );
    assert_eq!(
        by_ch["c_id_norm"],
        ("vega.hd.br", MatchKind::TvgId, MatchRule::TvgIdNormalized)
    );
    assert_eq!(
        by_ch["c_name_exact"],
        ("faixa_exato", MatchKind::Name, MatchRule::NameExact)
    );
    assert!(!by_ch.contains_key("c_name_stripped")); // duas grades igualmente compatíveis
    assert_eq!(
        by_ch["c_name_stripped2"],
        ("record_sp", MatchKind::Name, MatchRule::NameStripped)
    );
    assert_eq!(
        by_ch["c_fuzzy"],
        ("esporte_fuzzy", MatchKind::Fuzzy, MatchRule::Fuzzy)
    );
}

#[test]
fn evita_falsos_positivos_em_listas_comuns_e_auditoria_v2() {
    let epg = vec![
        epg_ch("aurora.sp", &["Aurora SP", "TV Aurora São Paulo"], 20),
        epg_ch("aurora.gen", &["Aurora"], 20),
        epg_ch("arena2.br", &["ARENA 2", "ARENA 2 HD"], 20),
        epg_ch("arena1.br", &["ARENA"], 20),
        epg_ch("quadra3.br", &["Quadra 3"], 20),
        epg_ch("cineteca.pipoca", &["Cineteca Pipoca"], 20),
        epg_ch("premium.ch", &["Premium"], 20),
        epg_ch("explorer.kids", &["Explorer Kids"], 20),
        epg_ch("zeta.plus", &["ZETA Plus"], 20),
        epg_ch("zeta.base", &["ZETA"], 20),
        epg_ch("delta.series", &["DELTA Series"], 20),
        epg_ch("canal.longo.sp", &["Canal Regional Muito Longo SP"], 20),
        epg_ch("canal.conhecido", &["Canal Conhecido"], 20),
    ];

    let canais = vec![
        chan("aurora_rj", "BR | Aurora RJ HD", Some("aurora.rj"), None),
        chan("sp_aurora", "SP - Aurora", None, None),
        chan("rj_aurora", "RJ - Aurora", None, None),
        chan("arena_1", "ESPORTES | ARENA FHD", Some("arena.br"), None),
        chan("br_arena_2", "BR | ARENA | 2", None, None),
        chan("zeta_2_box", "[ZETA 2] ZETA", None, None),
        chan("quadra_1", "Quadra HD", None, None),
        chan("quadra_2", "Quadra 2 HD", None, None),
        chan("tc_action", "Cineteca Action HD", None, None),
        chan("disc_ch", "Explorer Channel HD", None, None),
        chan("zeta_fam", "ZETA Family HD", None, None),
        chan("delta_sports", "DELTA Sports HD", None, None),
        chan("canal_longo_rj", "Canal Regional Muito Longo RJ HD", None, None),
        chan("canal_desconhecido", "Canal Desconhecido", None, None),
    ];

    let matches = match_channels(&canais, &epg);
    let by_ch: HashMap<_, _> = matches
        .iter()
        .map(|m| (m.channel_id.as_str(), m.epg_id.as_str()))
        .collect();

    // "BR | ARENA | 2" casa com "ARENA 2" (não com ARENA)
    assert_eq!(by_ch.get("br_arena_2"), Some(&"arena2.br"));
    // "ESPORTES | ARENA FHD" casa com "ARENA" (não com ARENA 2)
    assert_eq!(by_ch.get("arena_1"), Some(&"arena1.br"));
    // "SP - Aurora" casa com "Aurora SP" (não vira "aurora" genérico) e "RJ - Aurora" não casa com "Aurora" nem "Aurora SP"
    assert_eq!(by_ch.get("sp_aurora"), Some(&"aurora.sp"));

    // Todos os demais NÃO podem gerar falso positivo
    for forbidden in [
        "aurora_rj",
        "rj_aurora",
        "zeta_2_box",
        "quadra_1",
        "quadra_2",
        "tc_action",
        "disc_ch",
        "zeta_fam",
        "delta_sports",
        "canal_longo_rj",
        "canal_desconhecido",
    ] {
        assert!(
            !by_ch.contains_key(forbidden),
            "falso positivo para {forbidden}: {:?}",
            by_ch.get(forbidden)
        );
    }

    assert_eq!(normalize_tvg_id("aurora.rj"), "aurora rj");
    assert_ne!(normalize_tvg_id("aurora.rj"), normalize_tvg_id("aurora.sp"));
    assert!(conservative_similarity("aurora rj", "aurora sp").is_none());
    assert!(conservative_similarity("arena", "arena 2").is_none());
    assert!(conservative_similarity("canal desconhecido", "canal conhecido").is_none());
    assert!(conservative_similarity("cineteca action", "premium").is_none());
    assert!(conservative_similarity("canal exemplo esportes", "canal exemplo esporte").is_some());
}

#[test]
fn timeshift_aplica_deslocamento_ou_nao_casa_sem_atraso() {
    assert_eq!(extract_timeshift_secs("Aurora +1"), 3600);
    assert_eq!(extract_timeshift_secs("Aurora +2 HD"), 7200);
    assert_eq!(extract_timeshift_secs("Aurora HD"), 0);

    // Caso 1: EPG tem só "Aurora" -> "Aurora +1" casa aplicando +3600 s e "Aurora +2" aplica +7200 s
    let epg_base = vec![epg_ch("aurora.br", &["Aurora"], 10)];
    let canais = vec![
        chan("c0", "Aurora HD", None, None),
        chan("c1", "Aurora +1", None, None),
        chan("c2", "Aurora +2 FHD", None, None),
    ];
    let m = match_channels(&canais, &epg_base);
    let by_ch: HashMap<_, _> = m
        .iter()
        .map(|x| (x.channel_id.as_str(), (x.epg_id.as_str(), x.timeshift_secs)))
        .collect();
    assert_eq!(by_ch["c0"], ("aurora.br", 0));
    assert_eq!(by_ch["c1"], ("aurora.br", 3600));
    assert_eq!(by_ch["c2"], ("aurora.br", 7200));

    // Caso 2: EPG tem só "Aurora +1" -> "Aurora" (0) NÃO casa com "Aurora +1" e "Aurora +2" NÃO casa com "Aurora +1"
    let epg_ts = vec![epg_ch("aurora.plus1", &["Aurora +1"], 10)];
    let m2 = match_channels(&canais, &epg_ts);
    assert_eq!(m2.len(), 1);
    assert_eq!(m2[0].channel_id, "c1");
    assert_eq!(m2[0].timeshift_secs, 0);

    // Caso 3 (Auditoria revisão #1): tvg-id exato/normalizado não aplica +N duas vezes quando EPG já é +N
    let epg_multi = vec![
        epg_ch("aurora.base", &["Aurora"], 10),
        epg_ch("aurora.plus1", &["Aurora +1"], 10),
        epg_ch("aurora+2", &["Aurora"], 10),
    ];
    let chs_tvg = vec![
        chan("t_exact_plus1", "Aurora +1", Some("aurora.plus1"), None),
        chan("t_norm_plus2", "Aurora +2 FHD", Some("aurora+2.hd"), None),
        chan("t_base_plus1", "Aurora +1", Some("aurora.base"), None),
    ];
    let m3 = match_channels(&chs_tvg, &epg_multi);
    let by_tvg: HashMap<_, _> = m3
        .iter()
        .map(|x| (x.channel_id.as_str(), (x.epg_id.as_str(), x.rule, x.timeshift_secs)))
        .collect();
    assert_eq!(
        by_tvg["t_exact_plus1"],
        ("aurora.plus1", MatchRule::TvgIdExact, 0)
    );
    assert_eq!(
        by_tvg["t_norm_plus2"],
        ("aurora+2", MatchRule::TvgIdNormalized, 0)
    );
    assert_eq!(
        by_tvg["t_base_plus1"],
        ("aurora.base", MatchRule::TvgIdExact, 3600)
    );
}

#[test]
fn cabecalhos_espanhois_e_uf_ambigua() {
    assert_eq!(normalize("ES: Movistar"), "movistar");
    assert_eq!(normalize("ES | La 1"), "la 1");
    assert_eq!(normalize("[ES] Antena 3"), "antena 3");
    assert_eq!(normalize("ES - Aurora"), "es aurora");
    assert_eq!(normalize("(ES) Aurora"), "es aurora");
    assert_eq!(normalize("SP - Aurora"), "sp aurora");
}

#[test]
fn busca_candidatos_epg_por_semelhanca_e_consulta() {
    let ch = chan("c1", "BR | Quadra 2 FHD", Some("quadra2.br"), None);
    let epg_list = [
        epg_ch("aurora.sp", &["Aurora SP"], 10),
        epg_ch("quadra2.hd", &["Quadra 2 HD"], 25),
        epg_ch("quadra.hd", &["Quadra"], 25),
        epg_ch("arena.br", &["ARENA Brasil"], 25),
    ];
    let refs: Vec<_> = epg_list
        .iter()
        .map(|e| (Some("epg1"), Some("Fonte Principal"), e))
        .collect();

    let by_sim = search_epg_channels(&ch, None, &refs, 10);
    assert_eq!(by_sim[0].epg_id, "quadra2.hd");

    let by_query = search_epg_channels(&ch, Some("arena"), &refs, 10);
    assert_eq!(by_query.len(), 1);
    assert_eq!(by_query[0].epg_id, "arena.br");
}

#[test]
fn classificacao_multilingue_e_regras_conservadoras_sem_categoria() {
    let c1 = classify_programme("Time Azul x Time Verde", Some("Sports, Football"));
    assert!(c1.has_topic(Topic::Sports));
    assert_eq!(c1.sport_modality, Some(SportModality::Football));

    let c2 = classify_programme("GP de Interlagos", Some("Deportes / Automovilismo"));
    assert!(c2.has_topic(Topic::Sports));
    assert_eq!(c2.sport_modality, Some(SportModality::Motorsport));

    // Categoria genérica "Esportes" + modalidade conservadora extraída do título
    let c3 = classify_programme("Lakers vs Celtics - NBA", Some("Esportes"));
    assert!(c3.has_topic(Topic::Sports));
    assert_eq!(c3.sport_modality, Some(SportModality::Basketball));

    let c4 = classify_programme("Classificação Fórmula 1", None);
    assert!(c4.has_topic(Topic::Sports));
    assert_eq!(c4.sport_modality, Some(SportModality::Motorsport));

    // Auditoria #5: sem <category>, palavras ambíguas sozinhas NÃO bastam
    for ambig in [
        "A Luta pela Liberdade",
        "O Carioca",
        "Grande Prêmio do Cinema Brasileiro",
        "Grand Prix de Teatro",
        "Série A de Documentos",
        "Golf GTI Tuning",
    ] {
        let c = classify_programme(ambig, None);
        assert!(
            !c.has_topic(Topic::Sports),
            "falso positivo esportivo sem categoria em '{ambig}': {c:?}"
        );
    }

    assert!(classify_programme("Qualquer Coisa", Some("Películas")).has_topic(Topic::Movies));
    assert!(classify_programme("The Bear S02E03", None).has_topic(Topic::Series));
    assert!(classify_programme("jornal local", None).has_topic(Topic::News));
    assert!(classify_programme("Patrulha Canina", None).has_topic(Topic::Kids));
    assert!(classify_programme("Planeta Terra II", Some("Documentales")).has_topic(Topic::Documentaries));
}

#[test]
fn lista_de_desejos_agrupa_por_titulo_e_horario() {
    let now = 1_700_000_000;
    let canais = vec![
        Channel { number: Some(10), ..chan("ch1", "Quadra", None, None) },
        Channel { number: Some(20), ..chan("ch2", "Estreia", None, None) },
        Channel { number: Some(4), ..chan("ch3", "Aurora", None, None) },
        Channel { number: Some(30), ..chan("ch4", "Faixa", None, None) },
    ];
    let jogo = |cid: &str| {
        vec![Programme {
            channel_id: cid.into(),
            start: now - 600,
            stop: now + 1800,
            title: "Time Azul x Time Verde - Copa do Brasil".into(),
            desc: None,
            category: Some("Esportes".into()),
        }]
    };
    let p1 = jogo("e1");
    let p2 = jogo("e2");
    let p3 = jogo("e3");
    let p4 = vec![
        jogo("e4").pop().unwrap(),
        Programme {
            channel_id: "e4".into(),
            start: now + 480, // 8 min à frente
            stop: now + 4080,
            title: "GP da Austrália - Formula 1".into(),
            desc: None,
            category: None,
        },
        Programme {
            channel_id: "e4".into(),
            start: now + 900, // 15 min à frente (fora dos 10 min)
            stop: now + 4500,
            title: "F150 Automóveis".into(),
            desc: None,
            category: None,
        },
    ];
    let kws = vec![
        "Time Azul".to_string(),
        "Fórmula 1".to_string(),
        "F1".to_string(),
    ];
    let hits = find_wishlist_matches(&kws, &canais, now, |c| match c.id.as_str() {
        "ch1" => Some((&p1, 0)),
        "ch2" => Some((&p2, 0)),
        "ch3" => Some((&p3, 0)),
        "ch4" => Some((&p4, 0)),
        _ => None,
    });
    // Mesmo jogo nos 4 canais -> apenas 1 alerta agrupado com os 4 canais ordenados por número!
    assert_eq!(hits.len(), 2);
    assert!(hits[0].is_live);
    assert_eq!(hits[0].channels.len(), 4);
    assert_eq!(
        hits[0].channels.iter().map(|c| c.channel_id.as_str()).collect::<Vec<_>>(),
        vec!["ch3", "ch1", "ch2", "ch4"]
    );
    assert_eq!(hits[0].channel_id, "ch3");
    assert!(!hits[1].is_live);
    assert_eq!(hits[1].minutes_until, 8);
    assert_eq!(hits[1].channel_id, "ch4");

    assert_eq!(clamp_epg_offset_minutes(-800), -720);
    assert_eq!(clamp_epg_offset_minutes(900), 840);
    assert_eq!(clamp_epg_offset_minutes(-170), -180);
    assert_eq!(clamp_epg_offset_minutes(195), 210);
}

#[test]
#[ignore = "benchmark em release: 3 mil canais x 2 mil EPG (melhor caso e pior caso sem acerto exato)"]
fn benchmark_casamento_e_classificacao_3k_x_2k_7d() {
    let now = 1_797_000_000i64;
    // 1) Melhor caso (com tvg-id e nomes exatos/prefixos)
    let channels_best: Vec<Channel> = (0..3_000)
        .map(|i| {
            let suffix = ["HD", "FHD", "4K", "H265"][i % 4];
            let prefix = ["BR |", "ESPORTES |", "[BR]", "BR:"][i % 4];
            let tvg = (i % 3 == 0).then(|| format!("epg.{}.br", i % 2_000));
            chan(
                &format!("ch-{i}"),
                &format!("{prefix} Canal Rede {} {suffix}", i % 2_000),
                tvg.as_deref(),
                None,
            )
        })
        .collect();

    let epg_channels: Vec<EpgChannel> = (0..2_000)
        .map(|i| epg_ch(&format!("epg.{i}.br"), &[&format!("Canal Rede {i}")], 7 * 24))
        .collect();

    let t_best = Instant::now();
    let matched_best = match_channels(&channels_best, &epg_channels);
    let best_elapsed = t_best.elapsed();
    assert_eq!(matched_best.len(), 3_000);

    // 2) PIOR caso real: 3.000 canais × 2.000 nomes sem NENHUM acerto exato, com todos os tokens
    //    e números presentes no índice (forçando interseção real de listas de postagem).
    let words = [
        "canal", "rede", "brasil", "televisao", "entretenimento", "aberta", "nacional",
        "regional", "cultura", "cidade", "agora", "vida", "familia", "cinema", "esporte",
    ];
    let epg_worst: Vec<EpgChannel> = (0..2_000)
        .map(|i| {
            let w1 = words[i % words.len()];
            let w2 = words[(i / words.len()) % words.len()];
            let w3 = words[(i / 100) % words.len()];
            epg_ch(
                &format!("epg.worst.{i}"),
                &[&format!("Canal Rede {w1} {w2} {w3} 1")],
                20,
            )
        })
        .collect();
    let channels_worst: Vec<Channel> = (0..3_000)
        .map(|i| {
            let w1 = words[i % words.len()];
            let w2 = words[(i + 5) % words.len()];
            let w3 = words[(i + 11) % words.len()];
            let w4 = words[(i + 13) % words.len()];
            chan(
                &format!("worst-{i}"),
                &format!("BR | Canal Rede {w1} {w2} {w3} {w4} 1 HD"),
                None,
                None,
            )
        })
        .collect();

    let t_worst_build = Instant::now();
    let idx = EpgIndex::new(&epg_worst);
    let empty_ov = HashMap::new();
    let mut max_match_slice = Duration::ZERO;
    let mut matched_worst = 0usize;
    for chunk in channels_worst.chunks(64) {
        let s0 = Instant::now();
        matched_worst += idx.match_batch(chunk, &empty_ov).len();
        max_match_slice = max_match_slice.max(s0.elapsed());
    }
    let worst_elapsed = t_worst_build.elapsed();
    assert_eq!(matched_worst, 0);

    // 3) Classificação em fatias apenas da janela atual + próximas 6 h (~7 programas x 2.000 = 14.000)
    let cats = [
        Some("Sports, Football"),
        Some("Movies"),
        Some("Series"),
        Some("News"),
        Some("Kids"),
        Some("Documentary"),
    ];
    let mut programmes: Vec<Programme> = Vec::with_capacity(2_000 * 7);
    for c in 0..2_000 {
        for slot in 0..7 {
            let start = now + (slot as i64) * 3600;
            programmes.push(Programme {
                channel_id: format!("epg.{c}.br"),
                start,
                stop: start + 3600,
                title: format!("Programa {c}-{slot} Copa"),
                desc: None,
                category: cats[(c + slot) % cats.len()].map(str::to_string),
            });
        }
    }

    let t_idx = Instant::now();
    let mut max_topic_slice = Duration::ZERO;
    let mut classified = 0usize;
    for chunk in programmes.chunks(500) {
        let s0 = Instant::now();
        for p in chunk {
            let _ = classify_programme(&p.title, p.category.as_deref());
            classified += 1;
        }
        max_topic_slice = max_topic_slice.max(s0.elapsed());
    }
    let idx_elapsed = t_idx.elapsed();

    // 4) Caso degenerado: 3.000 "Canal Rede Brasil 1" × 2.000 "Canal Rede Brasil {palavra} 1"
    let degen_channels: Vec<Channel> = (0..3_000)
        .map(|i| chan(&format!("deg_{i}"), "Canal Rede Brasil 1", None, None))
        .collect();
    let degen_epg: Vec<EpgChannel> = (0..2_000)
        .map(|i| {
            let w = format!("palavra{i}");
            epg_ch(
                &format!("deg.{i}"),
                &[&format!("Canal Rede Brasil {w} 1")],
                10,
            )
        })
        .collect();
    let t_deg = Instant::now();
    let deg_idx = EpgIndex::new(&degen_epg);
    let mut deg_max_slice = Duration::ZERO;
    let mut deg_matched = 0usize;
    for chunk in degen_channels.chunks(64) {
        let s0 = Instant::now();
        deg_matched += deg_idx.match_batch(chunk, &empty_ov).len();
        deg_max_slice = deg_max_slice.max(s0.elapsed());
    }
    let deg_elapsed = t_deg.elapsed();
    assert_eq!(deg_matched, 0);

    eprintln!(
        "BENCH_EPG_CORE best_3k_x_2k={:?} worst_3k_x_2k={:?} worst_max_slice_64={:?} degen_3k_x_2k={:?} degen_max_slice_64={:?} classif_6h_14k={:?} max_topic_slice_500={:?} classified={}",
        best_elapsed,
        worst_elapsed,
        max_match_slice,
        deg_elapsed,
        deg_max_slice,
        idx_elapsed,
        max_topic_slice,
        classified
    );
    assert_eq!(classified, 14_000);
}

#[test]
fn indice_epg_em_lotes_preserva_regras_e_desempates() {
    let epg = vec![
        epg_ch("a", &["Aurora HD", "Aurora HD"], 1),
        epg_ch("b", &["Aurora"], 9),
        epg_ch("c", &["Canal Esporte Premium +1"], 3),
    ];
    let inteiro = EpgIndex::new(&epg);
    let mut fatiado = EpgIndex::with_capacity(epg.len());
    for pos in 0..epg.len() { fatiado.add_range(&epg, pos, 1); }
    let overrides = HashMap::new();
    for c in [chan("x", "Aurora", None, None), chan("y", "Canal Esporte Premium +1", None, None), chan("z", "nada", Some("a"), None)] {
        assert_eq!(inteiro.match_one(&c, &overrides), fatiado.match_one(&c, &overrides));
    }
}

#[test]
fn id_de_stream_so_vale_para_o_mesmo_painel() {
    let epg = [epg_ch("123", &["Outro Canal"], 1), epg_ch("nome", &["Nome"], 1)];
    let mut indice = EpgIndex::new(&epg);
    let mut canal = chan("c", "Nome", None, None);
    canal.url = "https://painel-a.invalid/live/u/p/123.ts".to_string();
    // Sem painel conhecido (guia de cabeçalho ou de outro painel): o id numérico é ignorado e vale o nome.
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "nome");
    indice.set_panel(panel_key("https://painel-b.invalid/xmltv.php?username=u&password=p"));
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "nome");
    // Mesmo host, outro usuário: também não vale.
    indice.set_panel(panel_key("https://painel-a.invalid/xmltv.php?username=outro&password=p"));
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "nome");
    // Mesmo host e usuário (porta implícita), inclusive pela forma sintética sem credenciais.
    indice.set_panel(panel_key("https://painel-a.invalid/xmltv.php?username=u&password=p"));
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "123");
    canal.url = xtream_ref_url(&canal.url).unwrap();
    assert!(!canal.url.contains("/p/"));
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "123");
    // Porta diferente é outro painel.
    indice.set_panel(panel_key("https://painel-a.invalid:8443/xmltv.php?username=u&password=p"));
    assert_eq!(indice.match_one(&canal, &HashMap::new()).unwrap().epg_id, "nome");
}

#[test]
fn chave_do_painel_nao_expoe_usuario_nem_senha() {
    let chave = panel_key("http://Painel.invalid:8080/live/meuuser/minhasenha/9.ts").unwrap();
    assert!(chave.starts_with("painel.invalid:8080|"));
    assert!(!chave.contains("meuuser") && !chave.contains("minhasenha"));
    assert_eq!(Some(chave), panel_key("http://painel.invalid:8080/get.php?username=meuuser&password=x&type=m3u"));
    assert!(panel_key("http://painel.invalid/movie/u/p/1.mp4").is_none());
}

#[test]
fn duplicata_sem_programacao_nao_gera_ambiguidade() {
    let indice = EpgIndex::new(&[epg_ch("vazio", &["Aurora"], 0), epg_ch("cheio", &["Aurora"], 5)]);
    assert_eq!(indice.match_one(&chan("c", "Aurora HD", None, None), &HashMap::new()).unwrap().epg_id, "cheio");
    let todos_vazios = EpgIndex::new(&[epg_ch("a", &["Aurora"], 0), epg_ch("b", &["Aurora"], 0)]);
    assert!(todos_vazios.match_one(&chan("c", "Aurora HD", None, None), &HashMap::new()).is_none());
}

#[test]
fn pais_e_idioma_tambem_saem_do_nome_do_canal() {
    let indice = EpgIndex::new(&[epg_ch("aurora.br", &["Aurora"], 1), epg_ch("aurora.us", &["Aurora"], 1)]);
    assert_eq!(indice.match_one(&chan("c", "BR: Aurora FHD", None, None), &HashMap::new()).unwrap().epg_id, "aurora.br");
    let dois = EpgIndex::new(&[epg_ch("canal5.mx", &["Canal 5"], 1), epg_ch("canal5.fr", &["Canal 5"], 1)]);
    let mut mexicano = chan("c", "Canal 5", None, None);
    mexicano.group = Some("LATINO | Mexico".into());
    assert_eq!(dois.match_one(&mexicano, &HashMap::new()).map(|m| m.epg_id), Some("canal5.mx".to_string()));
}