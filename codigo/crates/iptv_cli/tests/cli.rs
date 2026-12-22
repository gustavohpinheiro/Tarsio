// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Testes de integração do binário `iptv` sobre fixtures sintéticas (hosts `.invalid`).

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(nome: &str) -> String {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("tests/fixtures");
    p.push(nome);
    p.to_string_lossy().into_owned()
}

fn iptv(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iptv"))
        .args(args)
        .output()
        .expect("falha ao executar o binário iptv")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn parse_m3u_resume_canais_grupos_e_avisos() {
    let o = iptv(&["parse-m3u", &fixture("canais.m3u")]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(out.contains("canais: 3\n"), "{out}");
    assert!(out.contains("grupos: 2\n"), "{out}");
    assert!(out.contains("Notícias: 2"), "{out}");
    assert!(out.contains("Esportes: 1"), "{out}");
    assert!(out.contains("avisos: 1\n"), "{out}");
    assert!(out.contains("#EXTINF sem URL"), "{out}");
    assert!(
        out.contains("epg: http://exemplo.invalid/guia.xml"),
        "{out}"
    );
}

#[test]
fn search_encontra_por_prefixo_sem_acentos() {
    let o = iptv(&["search", &fixture("canais.m3u"), "jornal"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(out.contains("3\tJornal Três"), "{out}");
    assert!(out.contains("1 resultado(s)"), "{out}");
    let vazio = iptv(&["search", &fixture("canais.m3u"), "zzzz"]);
    assert!(stdout(&vazio).contains("0 resultado(s)"));
}

#[test]
fn epg_now_mostra_agora_e_a_seguir() {
    // 2026-12-11 20:30Z
    let o = iptv(&[
        "epg-now",
        &fixture("guia.xml"),
        "canal.um",
        "--now",
        "1797021000",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(
        out.contains("agora: 2026-12-11 20:00Z - 2026-12-11 21:00Z Jornal Exemplo"),
        "{out}"
    );
    assert!(
        out.contains("a seguir: 2026-12-11 21:00Z - 2026-12-11 22:00Z Filme Exemplo"),
        "{out}"
    );

    let sem = iptv(&["epg-now", &fixture("guia.xml"), "nao.existe", "--now", "1"]);
    assert_eq!(sem.status.code(), Some(2));
    assert!(stderr(&sem).contains("nenhum programa"));
}

#[test]
fn catchup_url_renderiza_modelo_do_canal() {
    let o = iptv(&[
        "catchup-url",
        &fixture("canais.m3u"),
        &fixture("guia.xml"),
        "canal.um",
        "--at",
        "1797021000",
        "--now",
        "1797022000",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(
        stdout(&o).trim(),
        "http://exemplo.invalid/arquivo/1797019200-1797022800.m3u8"
    );

    // canal sem catch-up
    let sem = iptv(&[
        "catchup-url",
        &fixture("canais.m3u"),
        &fixture("guia.xml"),
        "canal.dois",
        "--at",
        "1797021000",
        "--now",
        "1797022000",
    ]);
    assert_eq!(sem.status.code(), Some(2));
    assert!(
        stderr(&sem).contains("não declara catch-up"),
        "{}",
        stderr(&sem)
    );

    // fora da janela de 3 dias
    let velho = iptv(&[
        "catchup-url",
        &fixture("canais.m3u"),
        &fixture("guia.xml"),
        "canal.um",
        "--at",
        "1797021000",
        "--now",
        "1798000000",
    ]);
    assert_eq!(velho.status.code(), Some(2));
    assert!(
        stderr(&velho).contains("fora da janela"),
        "{}",
        stderr(&velho)
    );
}

#[test]
fn export_config_remove_senha_e_respeita_idioma() {
    let o = iptv(&[
        "export-config",
        "--lang",
        "es",
        "Minha=http://exemplo.invalid/l.m3u?password=segredo&x=1",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(!out.contains("segredo"), "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON válido");
    assert_eq!(v["version"], 1);
    assert_eq!(v["preferences"]["ui_language"], "es");
    assert_eq!(v["sources"][0]["name"], "Minha");
    assert_eq!(v["sources"][0]["secret_required"], true);

    let ruim = iptv(&["export-config", "--lang", "xx"]);
    assert_eq!(ruim.status.code(), Some(2));
}

#[test]
fn erros_de_uso() {
    let sem_args = iptv(&[]);
    assert_eq!(sem_args.status.code(), Some(2));
    assert!(stderr(&sem_args).contains("uso: iptv"));
    let desconhecido = iptv(&["voar"]);
    assert_eq!(desconhecido.status.code(), Some(2));
    let arquivo = iptv(&["parse-m3u", "nao_existe.m3u"]);
    assert_eq!(arquivo.status.code(), Some(2));
    assert!(stderr(&arquivo).contains("não foi possível ler"));
    assert!(iptv(&["--help"]).status.success());
}
