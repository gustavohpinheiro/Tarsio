// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! `versions`/`preferred_version` usam o índice de busca: com um catálogo grande não varrem as linhas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use iptv_ffi::{Engine, FavoriteRef, MediaKind, SecretStore};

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

/// `total` filmes sintéticos (título e ano únicos) mais o filme alvo, em `host`.
fn big_list(host: &str, total: usize) -> String {
    let mut out = String::from("#EXTM3U\n");
    for n in 0..total {
        out.push_str(&format!("#EXTINF:-1 group-title=\"Cat{}\",Filme Sintetico {n} ({})\nhttp://{host}/movie/u/p/{n}.mp4\n", n % 40, 1950 + n % 70));
    }
    out.push_str(&format!("#EXTINF:-1 group-title=\"Cat1\",Alvo Raro (2011) HD\nhttp://{host}/movie/u/p/alvo.mp4\n"));
    out
}

#[test]
fn versoes_de_filme_num_catalogo_grande_usam_o_indice() {
    // 186 mil na TV; 30 mil bastam para distinguir consulta indexada de varredura
    let total = if cfg!(debug_assertions) { 6_000 } else { 30_000 };
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let a = e.add_source_m3u_bytes("A".into(), big_list("a.invalid", total).into_bytes()).unwrap();
    let b = e.add_source_m3u_bytes("B".into(), big_list("b.invalid", total).into_bytes()).unwrap();
    e.set_active_source(a.clone());
    let alvo = e.search(String::from("Alvo Raro"), 10).unwrap().movies.into_iter().next().expect("alvo na fonte ativa");
    let reference = FavoriteRef { source_id: a.clone(), kind: MediaKind::Movie, item_id: alvo.id.clone() };

    let started = Instant::now();
    let versions = e.versions(reference.clone()).unwrap();
    let preferred = e.preferred_version(reference.clone()).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(versions.len(), 2, "uma versão por lista, e só o alvo");
    let sources: Vec<&str> = versions.iter().map(|v| v.source_id.as_str()).collect();
    assert_eq!(sources, [a.as_str(), b.as_str()], "ordem das fontes e do provedor");
    assert!(versions.iter().all(|v| v.title.starts_with("Alvo Raro")));
    assert!(preferred.is_none(), "sem escolha gravada");
    e.choose_version(FavoriteRef { source_id: b.clone(), kind: MediaKind::Movie, item_id: versions[1].id.clone() }).unwrap();
    assert_eq!(e.preferred_version(reference).unwrap().unwrap().source_id, b);
    // Limite folgado, só em release (a varredura antiga lia 2 x 30 mil linhas por chamada); a prova
    // estrutural de que o índice é usado está em `titulo_curto_...` e em `candidatos_do_indice...`.
    assert!(cfg!(debug_assertions) || elapsed.as_millis() < 2_000, "versions + preferred_version levaram {elapsed:?}");
}

fn engine_with(list: String) -> (tempfile::TempDir, Arc<Engine>, String) {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::new(dir.path().to_string_lossy().into_owned(), Arc::new(Vault::default()), "teste".into()).unwrap();
    let id = e.add_source_m3u_bytes("A".into(), list.into_bytes()).unwrap();
    e.set_active_source(id.clone());
    (dir, e, id)
}

#[test]
fn titulo_curto_no_fim_de_milhares_que_comecam_igual_ainda_acha_as_versoes() {
    // 3000 títulos "Mala N" (começam por "m", mas a palavra é outra), 1200 "M Outro N" (a palavra "m"
    // aparece, mas não é o título) e "M (1931)" na última posição, em duas fontes.
    let mut list = String::from("#EXTM3U
");
    for n in 0..3000 {
        list.push_str(&format!("#EXTINF:-1 group-title=\"G\",Mala {n} (1990)
http://h/movie/u/p/a{n}.mp4
"));
    }
    for n in 0..1200 {
        list.push_str(&format!("#EXTINF:-1 group-title=\"G\",M Outro {n} (2000)
http://h/movie/u/p/b{n}.mp4
"));
    }
    list.push_str("#EXTINF:-1 group-title=\"G\",M (1931)
http://h/movie/u/p/final.mp4
");
    let (_d, e, a) = engine_with(list.clone());
    let b = e.add_source_m3u_bytes("B".into(), list.replace("http://h/", "http://j/").into_bytes()).unwrap();
    let alvo = e.search("m 1931".into(), 10).unwrap().movies.into_iter().find(|m| m.title.starts_with("M (")).expect("M (1931)");
    let versions = e.versions(FavoriteRef { source_id: a.clone(), kind: MediaKind::Movie, item_id: alvo.id }).unwrap();
    let sources: Vec<&str> = versions.iter().map(|v| v.source_id.as_str()).collect();
    assert_eq!(sources, [a.as_str(), b.as_str()], "o próprio item e a versão da outra lista");
}
